import { createHash } from "node:crypto";
import { existsSync, readFileSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { expect, test, type Page, type Response } from "@playwright/test";

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);
const docsDir = path.resolve(__dirname, "../..");
const distDir = path.join(docsDir, ".vitepress", "dist");
const distWasmDir = path.join(distDir, "wasm");
const distHeadersPath = path.join(distDir, "_headers");

const WASM_FINGERPRINT_FILES = ["lumen_wasm.js", "lumen_wasm_bg.wasm"] as const;
const WASM_VERSION_RE = /^[0-9a-f]{16}$/;
const DEPRECATION_WARN_RE =
  /deprecated parameters for the initialization function/i;
const NETWORK_ERROR_RE = /network\s+(?:error|failure)/i;
const FORBIDDEN_NETWORK_DIAGNOSTIC_RE = /stale|WASM runtime error/i;

type PageDiagnostics = {
  pageErrors: Error[];
  consoleErrors: string[];
  deprecationWarnings: string[];
};

function attachDiagnostics(page: Page): PageDiagnostics {
  const diagnostics: PageDiagnostics = {
    pageErrors: [],
    consoleErrors: [],
    deprecationWarnings: [],
  };

  page.on("pageerror", (err) => {
    diagnostics.pageErrors.push(err);
  });

  page.on("console", (msg) => {
    const type = msg.type();
    const text = msg.text();
    if (type === "error") {
      diagnostics.consoleErrors.push(text);
    } else if (type === "warning" && DEPRECATION_WARN_RE.test(text)) {
      diagnostics.deprecationWarnings.push(text);
    }
  });

  return diagnostics;
}

function computeDistWasmVersion(): string | null {
  const filePaths = WASM_FINGERPRINT_FILES.map((name) =>
    path.join(distWasmDir, name),
  );
  if (!filePaths.every((filePath) => existsSync(filePath))) {
    return null;
  }

  const hash = createHash("sha256");
  for (const filename of WASM_FINGERPRINT_FILES) {
    const bytes = readFileSync(path.join(distWasmDir, filename));
    hash.update(filename);
    hash.update("\0");
    hash.update(String(bytes.byteLength));
    hash.update("\0");
    hash.update(bytes);
    hash.update("\0");
  }
  return hash.digest("hex").slice(0, 16);
}

async function waitForPlaygroundReady(page: Page) {
  await expect(page.locator(".wasm-playground .status-indicator")).toContainText(
    "Ready (lumen-wasm v",
    { timeout: 20_000 },
  );
}

async function selectPlaygroundExample(
  page: Page,
  key: "hello" | "records",
  label: string,
) {
  const mobileSelect = page.locator("#mobile-example-select");
  if (await mobileSelect.isVisible()) {
    await mobileSelect.selectOption(key);
  } else {
    await page
      .locator(".playground-sidebar .example-item", { hasText: label })
      .click();
  }
  await expect(page.locator(".playground-console .output")).toHaveText(
    `Ready to run "${label}"`,
  );
}

async function navigateAwayAndBackInSpa(page: Page) {
  await page.evaluate(() => {
    (window as Window & { __lumenSpaAlive?: string }).__lumenSpaAlive = "alive";
  });

  const awayLink = page
    .locator('.VPPage a[href$="/examples/hello-world"]')
    .first();
  await expect(awayLink).toBeVisible();
  await awayLink.click();
  await page.waitForURL(/\/examples\/hello-world/);
  await expect(page.locator(".wasm-playground")).toHaveCount(0);

  const aliveAfterAway = await page.evaluate(
    () => (window as Window & { __lumenSpaAlive?: string }).__lumenSpaAlive,
  );
  expect(aliveAfterAway).toBe("alive");

  await page.goBack();
  await page.waitForURL(/\/playground/);
  await expect(page.locator(".wasm-playground")).toHaveCount(1);

  const aliveAfterBack = await page.evaluate(
    () => (window as Window & { __lumenSpaAlive?: string }).__lumenSpaAlive,
  );
  expect(aliveAfterBack).toBe("alive");
}

function patchFaultingWasmExport(
  body: string,
  exportName: "run_snippet" | "check",
): { patched: string; error: string | null } {
  const exportDecl = new RegExp(`export\\s+function\\s+${exportName}\\s*\\(`);
  if (!exportDecl.test(body)) {
    return {
      patched: body,
      error: `Expected export function ${exportName}(...) in lumen_wasm.js`,
    };
  }
  const patched =
    body.replace(exportDecl, `function __real_${exportName}(`) +
    `\nexport function ${exportName}() {\n  throw new WebAssembly.RuntimeError("unreachable");\n}\n`;
  return { patched, error: null };
}

test.describe("Playground WASM versioned caching and reload resilience", () => {
  test("unmocked versioned load emits zero deprecation warnings and runs offline presets", async ({
    page,
  }) => {
    const diagnostics = attachDiagnostics(page);
    const jsResponses: Response[] = [];
    const wasmResponses: Response[] = [];

    page.on("response", (response) => {
      const url = new URL(response.url());
      if (url.pathname.endsWith("/wasm/lumen_wasm.js")) {
        jsResponses.push(response);
      } else if (url.pathname.endsWith("/wasm/lumen_wasm_bg.wasm")) {
        wasmResponses.push(response);
      }
    });

    await page.goto("/playground");
    await waitForPlaygroundReady(page);

    expect(jsResponses).toHaveLength(1);
    expect(wasmResponses).toHaveLength(1);
    expect(jsResponses[0].status()).toBe(200);
    expect(wasmResponses[0].status()).toBe(200);

    const jsUrl = new URL(jsResponses[0].url());
    const wasmUrl = new URL(wasmResponses[0].url());
    const jsVersion = jsUrl.searchParams.get("v");
    const wasmVersion = wasmUrl.searchParams.get("v");

    expect(jsVersion).toMatch(WASM_VERSION_RE);
    expect(wasmVersion).toBe(jsVersion);
    expect(jsUrl.searchParams.has("reload")).toBe(false);
    expect(jsUrl.searchParams.has("retry")).toBe(false);
    expect(wasmUrl.searchParams.has("reload")).toBe(false);
    expect(wasmUrl.searchParams.has("retry")).toBe(false);
    expect(jsUrl.search).toBe(`?v=${jsVersion}`);
    expect(wasmUrl.search).toBe(`?v=${jsVersion}`);

    const expectedDistVersion = computeDistWasmVersion();
    if (expectedDistVersion !== null) {
      expect(jsVersion).toBe(expectedDistVersion);
      expect(wasmVersion).toBe(expectedDistVersion);
    }

    const runBtn = page.locator(".wasm-playground button", { hasText: "Run" });
    const okOutput = page.locator(".playground-console .output.ok");

    await selectPlaygroundExample(page, "records", "Records");
    await runBtn.click();
    await expect(okOutput).toHaveText("5.0");

    await selectPlaygroundExample(page, "hello", "Hello World");
    await runBtn.click();
    await expect(okOutput).toHaveText("Hello, World!");

    expect(diagnostics.pageErrors).toEqual([]);
    expect(diagnostics.consoleErrors).toEqual([]);
    expect(diagnostics.deprecationWarnings).toEqual([]);
  });

  test("HTTP 503 on initial lumen_wasm_bg.wasm surfaces clean network diagnostic, avoids auto-retry loops, and recovers via ?retry=1&v=<hash>", async ({
    page,
  }) => {
    const diagnostics = attachDiagnostics(page);
    const jsRequests: URL[] = [];
    const wasmRequests: URL[] = [];
    let failWasmWith503 = true;

    await page.route("**/wasm/lumen_wasm.js*", async (route) => {
      jsRequests.push(new URL(route.request().url()));
      await route.continue();
    });

    await page.route("**/wasm/lumen_wasm_bg.wasm*", async (route) => {
      wasmRequests.push(new URL(route.request().url()));
      if (failWasmWith503) {
        await route.fulfill({
          status: 503,
          headers: {
            "content-type": "text/plain; charset=utf-8",
            "cache-control": "no-store",
          },
          body: "Service Unavailable",
        });
        return;
      }
      await route.continue();
    });

    await page.goto("/playground");

    const statusIndicator = page.locator(".wasm-playground .status-indicator");
    const errorOutput = page.locator(".playground-console .output.error");

    await expect(statusIndicator).toContainText("WASM not available", {
      timeout: 20_000,
    });
    await expect(errorOutput).toContainText("503");
    await expect(errorOutput).toContainText(/HTTP 503|network\s+(?:error|failure)/i);
    await expect(errorOutput).not.toContainText(FORBIDDEN_NETWORK_DIAGNOSTIC_RE);

    await page.waitForTimeout(350);
    expect(jsRequests).toHaveLength(1);
    expect(wasmRequests).toHaveLength(1);

    const version = jsRequests[0].searchParams.get("v");
    expect(version).toMatch(WASM_VERSION_RE);
    expect(jsRequests[0].search).toBe(`?v=${version}`);
    expect(wasmRequests[0].search).toBe(`?v=${version}`);
    expect(jsRequests.some((u) => u.searchParams.has("reload"))).toBe(false);
    expect(wasmRequests.some((u) => u.searchParams.has("reload"))).toBe(false);
    expect(diagnostics.pageErrors).toEqual([]);

    failWasmWith503 = false;
    await navigateAwayAndBackInSpa(page);
    await waitForPlaygroundReady(page);

    expect(jsRequests).toHaveLength(2);
    expect(wasmRequests).toHaveLength(2);
    expect(jsRequests[1].searchParams.get("retry")).toBe("1");
    expect(jsRequests[1].searchParams.get("v")).toBe(version);
    expect(jsRequests[1].searchParams.has("reload")).toBe(false);
    expect(jsRequests[1].search).toBe(`?retry=1&v=${version}`);
    expect(wasmRequests[1].searchParams.get("retry")).toBe("1");
    expect(wasmRequests[1].searchParams.get("v")).toBe(version);
    expect(wasmRequests[1].searchParams.has("reload")).toBe(false);
    expect(wasmRequests[1].search).toBe(`?retry=1&v=${version}`);

    await page.locator(".wasm-playground button", { hasText: "Run" }).click();
    await expect(page.locator(".playground-console .output.ok")).toHaveText(
      "Hello, World!",
    );

    expect(diagnostics.pageErrors).toEqual([]);
    expect(diagnostics.deprecationWarnings).toEqual([]);
  });

  test("offline abort on initial lumen_wasm.js surfaces network error without auto-retry loop and recovers via ?retry=1&v=<hash>", async ({
    page,
  }) => {
    const diagnostics = attachDiagnostics(page);
    const jsRequests: URL[] = [];
    const wasmRequests: URL[] = [];
    let abortJs = true;

    await page.route("**/wasm/lumen_wasm.js*", async (route) => {
      jsRequests.push(new URL(route.request().url()));
      if (abortJs) {
        await route.abort("internetdisconnected");
        return;
      }
      await route.continue();
    });

    await page.route("**/wasm/lumen_wasm_bg.wasm*", async (route) => {
      wasmRequests.push(new URL(route.request().url()));
      await route.continue();
    });

    await page.goto("/playground");

    const statusIndicator = page.locator(".wasm-playground .status-indicator");
    const errorOutput = page.locator(".playground-console .output.error");

    await expect(statusIndicator).toContainText("WASM not available", {
      timeout: 20_000,
    });
    await expect(errorOutput).toContainText(NETWORK_ERROR_RE);
    await expect(errorOutput).not.toContainText(FORBIDDEN_NETWORK_DIAGNOSTIC_RE);

    await page.waitForTimeout(350);
    expect(jsRequests).toHaveLength(1);
    expect(wasmRequests).toHaveLength(0);

    const version = jsRequests[0].searchParams.get("v");
    expect(version).toMatch(WASM_VERSION_RE);
    expect(jsRequests[0].search).toBe(`?v=${version}`);
    expect(jsRequests[0].searchParams.has("reload")).toBe(false);
    expect(diagnostics.pageErrors).toEqual([]);

    abortJs = false;
    await navigateAwayAndBackInSpa(page);
    await waitForPlaygroundReady(page);

    expect(jsRequests).toHaveLength(2);
    expect(wasmRequests).toHaveLength(1);
    expect(jsRequests[1].searchParams.get("retry")).toBe("1");
    expect(jsRequests[1].searchParams.get("v")).toBe(version);
    expect(jsRequests[1].searchParams.has("reload")).toBe(false);
    expect(jsRequests[1].search).toBe(`?retry=1&v=${version}`);
    expect(wasmRequests[0].searchParams.get("retry")).toBe("1");
    expect(wasmRequests[0].searchParams.get("v")).toBe(version);
    expect(wasmRequests[0].searchParams.has("reload")).toBe(false);
    expect(wasmRequests[0].search).toBe(`?retry=1&v=${version}`);

    await page.locator(".wasm-playground button", { hasText: "Run" }).click();
    await expect(page.locator(".playground-console .output.ok")).toHaveText(
      "Hello, World!",
    );

    expect(diagnostics.pageErrors).toEqual([]);
    expect(diagnostics.deprecationWarnings).toEqual([]);
  });

  test("runtime fault reload bypasses aggressive max-age=3600 caching on both JS and .wasm", async ({
    page,
  }) => {
    const diagnostics = attachDiagnostics(page);
    const jsRequests: URL[] = [];
    const wasmRequests: URL[] = [];
    let serveFaultingJs = true;
    let routeError: string | null = null;

    await page.route("**/wasm/lumen_wasm.js*", async (route) => {
      jsRequests.push(new URL(route.request().url()));
      const response = await route.fetch();
      let body = await response.text();

      if (serveFaultingJs) {
        const result = patchFaultingWasmExport(body, "run_snippet");
        if (result.error) {
          routeError = result.error;
        }
        body = result.patched;
      }

      const headers: Record<string, string> = {
        ...response.headers(),
        "content-type": "application/javascript; charset=utf-8",
        "cache-control": "public, max-age=3600",
      };
      delete headers["content-length"];
      delete headers["content-encoding"];

      await route.fulfill({
        status: response.status(),
        headers,
        body,
      });
    });

    await page.route("**/wasm/lumen_wasm_bg.wasm*", async (route) => {
      wasmRequests.push(new URL(route.request().url()));
      const response = await route.fetch();
      const body = await response.body();

      const headers: Record<string, string> = {
        ...response.headers(),
        "content-type": "application/wasm",
        "cache-control": "public, max-age=3600",
      };
      delete headers["content-length"];
      delete headers["content-encoding"];

      await route.fulfill({
        status: response.status(),
        headers,
        body,
      });
    });

    await page.goto("/playground");
    await waitForPlaygroundReady(page);
    expect(routeError).toBeNull();
    expect(jsRequests).toHaveLength(1);
    expect(wasmRequests).toHaveLength(1);

    const version = jsRequests[0].searchParams.get("v");
    expect(version).toMatch(WASM_VERSION_RE);
    expect(jsRequests[0].search).toBe(`?v=${version}`);
    expect(wasmRequests[0].search).toBe(`?v=${version}`);

    const runBtn = page.locator(".wasm-playground button", { hasText: "Run" });
    const statusIndicator = page.locator(".wasm-playground .status-indicator");
    const errorOutput = page.locator(".playground-console .output.error");

    // 1st click triggers trapped run_snippet without auto-reloading
    await runBtn.click();
    await expect(errorOutput).toContainText("WASM runtime error during run_snippet");
    await expect(errorOutput).toContainText("unreachable");
    await expect(statusIndicator).toContainText("WASM runtime fault");
    await expect(runBtn).toBeEnabled();

    await page.waitForTimeout(350);
    expect(jsRequests).toHaveLength(1);
    expect(wasmRequests).toHaveLength(1);

    // 2nd click reloads clean JS and .wasm, bypassing max-age=3600 cache
    serveFaultingJs = false;
    await runBtn.click();
    await expect(page.locator(".playground-console .output.ok")).toHaveText(
      "Hello, World!",
      { timeout: 20_000 },
    );
    await expect(statusIndicator).toContainText("Ready (lumen-wasm v");
    await expect(runBtn).toBeEnabled();

    expect(jsRequests).toHaveLength(2);
    expect(wasmRequests).toHaveLength(2);
    expect(jsRequests[1].search.startsWith("?reload=1")).toBe(true);
    expect(wasmRequests[1].search.startsWith("?reload=1")).toBe(true);
    expect(jsRequests[1].search).toBe(`?reload=1&v=${version}`);
    expect(wasmRequests[1].search).toBe(`?reload=1&v=${version}`);
    expect(diagnostics.deprecationWarnings).toEqual([]);
    expect(diagnostics.pageErrors).toEqual([]);
  });

  test("transient HTTP 503 during fault-triggered reload classifies as network error and recovers via ?reload=1&retry=1&v=<hash>", async ({
    page,
  }) => {
    const diagnostics = attachDiagnostics(page);
    const jsRequests: URL[] = [];
    const wasmRequests: URL[] = [];
    let jsMode: "fault" | "clean" = "fault";
    let wasmMode: "ok" | "503" = "ok";
    let routeError: string | null = null;

    await page.route("**/wasm/lumen_wasm.js*", async (route) => {
      jsRequests.push(new URL(route.request().url()));
      if (jsMode === "clean") {
        await route.continue();
        return;
      }

      const response = await route.fetch();
      const rawBody = await response.text();
      const result = patchFaultingWasmExport(rawBody, "run_snippet");
      if (result.error) {
        routeError = result.error;
      }

      const headers: Record<string, string> = {
        ...response.headers(),
        "content-type": "application/javascript; charset=utf-8",
        "cache-control": "no-store",
      };
      delete headers["content-length"];
      delete headers["content-encoding"];

      await route.fulfill({
        status: response.status(),
        headers,
        body: result.patched,
      });
    });

    await page.route("**/wasm/lumen_wasm_bg.wasm*", async (route) => {
      wasmRequests.push(new URL(route.request().url()));
      if (wasmMode === "503") {
        await route.fulfill({
          status: 503,
          headers: {
            "content-type": "text/plain; charset=utf-8",
            "cache-control": "no-store",
          },
          body: "Service Unavailable",
        });
        return;
      }
      await route.continue();
    });

    await page.goto("/playground");
    await waitForPlaygroundReady(page);
    expect(routeError).toBeNull();
    expect(jsRequests).toHaveLength(1);
    expect(wasmRequests).toHaveLength(1);

    const version = jsRequests[0].searchParams.get("v");
    expect(version).toMatch(WASM_VERSION_RE);
    expect(jsRequests[0].search).toBe(`?v=${version}`);
    expect(wasmRequests[0].search).toBe(`?v=${version}`);

    const runBtn = page.locator(".wasm-playground button", { hasText: "Run" });
    const statusIndicator = page.locator(".wasm-playground .status-indicator");
    const errorOutput = page.locator(".playground-console .output.error");

    // Click 1: run_snippet traps with WebAssembly.RuntimeError
    await runBtn.click();
    await expect(errorOutput).toContainText("WASM runtime error during run_snippet");
    await expect(statusIndicator).toContainText("WASM runtime fault");
    await expect(runBtn).toBeEnabled();
    expect(jsRequests).toHaveLength(1);
    expect(wasmRequests).toHaveLength(1);

    // Click 2: fault reload encounters transient HTTP 503 on .wasm
    jsMode = "clean";
    wasmMode = "503";
    await runBtn.click();
    await expect(errorOutput).toContainText(NETWORK_ERROR_RE, {
      timeout: 20_000,
    });
    await expect(errorOutput).toContainText("503");
    await expect(errorOutput).not.toContainText(FORBIDDEN_NETWORK_DIAGNOSTIC_RE);
    await expect(runBtn).toBeEnabled();

    await page.waitForTimeout(350);
    expect(jsRequests).toHaveLength(2);
    expect(wasmRequests).toHaveLength(2);
    expect(jsRequests[1].search).toBe(`?reload=1&v=${version}`);
    expect(wasmRequests[1].search).toBe(`?reload=1&v=${version}`);

    // Click 3: .wasm restored to 200 -> recovers via ?reload=1&retry=1&v=<hash>
    wasmMode = "ok";
    await runBtn.click();
    await expect(page.locator(".playground-console .output.ok")).toHaveText(
      "Hello, World!",
      { timeout: 20_000 },
    );
    await expect(statusIndicator).toContainText("Ready (lumen-wasm v");
    await expect(runBtn).toBeEnabled();

    expect(jsRequests).toHaveLength(3);
    expect(wasmRequests).toHaveLength(3);
    expect(jsRequests[2].search.startsWith("?reload=1")).toBe(true);
    expect(wasmRequests[2].search.startsWith("?reload=1")).toBe(true);
    expect(jsRequests[2].search).toBe(`?reload=1&retry=1&v=${version}`);
    expect(wasmRequests[2].search).toBe(`?reload=1&retry=1&v=${version}`);
    expect(diagnostics.deprecationWarnings).toEqual([]);
    expect(diagnostics.pageErrors).toEqual([]);
  });

  test("built docs/.vitepress/dist/_headers sets WASM revalidation without broad policy overrides", () => {
    test.skip(!existsSync(distDir), "docs/.vitepress/dist is not present on disk");

    expect(
      existsSync(distHeadersPath),
      `Expected built _headers artifact at ${distHeadersPath}`,
    ).toBe(true);

    const content = readFileSync(distHeadersPath, "utf8");
    const nonCommentLines = content
      .split(/\r?\n/)
      .map((line) => line.trim())
      .filter((line) => line.length > 0 && !line.startsWith("#"));

    const wasmRuleIndex = nonCommentLines.indexOf("/wasm/*");
    expect(wasmRuleIndex).toBeGreaterThanOrEqual(0);

    const wasmRuleHeaders: string[] = [];
    for (let i = wasmRuleIndex + 1; i < nonCommentLines.length; i++) {
      const line = nonCommentLines[i];
      if (line.startsWith("/") || /^https?:\/\//i.test(line)) {
        break;
      }
      wasmRuleHeaders.push(line);
    }
    expect(wasmRuleHeaders).toContain(
      "Cache-Control: public, max-age=0, must-revalidate",
    );

    for (const line of nonCommentLines) {
      expect(line).not.toBe("/*");
      expect(line).not.toMatch(/^Content-Security-Policy\s*:/i);
      expect(line).not.toMatch(/^Permissions-Policy\s*:/i);
    }
  });
});
