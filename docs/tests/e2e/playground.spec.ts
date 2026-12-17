import { expect, test, type Locator, type Page } from "@playwright/test";

function attachErrorGuard(page: Page): Error[] {
  const errors: Error[] = [];
  page.on("pageerror", (err) => errors.push(err));
  return errors;
}

function lumenBlockContaining(page: Page, snippet: string): Locator {
  return page
    .locator('div[class*="language-lumen"]')
    .filter({ has: page.locator("pre code", { hasText: snippet }) })
    .first();
}

async function waitForPlaygroundReady(page: Page) {
  await expect(page.locator(".wasm-playground .status-indicator")).toContainText(
    "Ready (lumen-wasm v",
    { timeout: 20_000 },
  );
}

function encodePlaygroundHash(code: string): string {
  return `#code=${Buffer.from(code, "utf8").toString("base64url")}`;
}

async function installFaultingWasmExportRoute(
  page: Page,
  exportName: "run_snippet" | "check",
) {
  const initialUrls: string[] = [];
  const reloadUrls: string[] = [];
  let routeError: string | null = null;

  await page.route("**/wasm/lumen_wasm.js*", async (route) => {
    const url = new URL(route.request().url());
    const isReload = url.searchParams.has("reload");
    const response = await route.fetch();
    let body = await response.text();

    if (isReload) {
      reloadUrls.push(url.pathname + url.search);
    } else {
      initialUrls.push(url.pathname + url.search);
      const exportDecl = new RegExp(
        `export\\s+function\\s+${exportName}\\s*\\(`,
      );
      if (!exportDecl.test(body)) {
        routeError = `Expected export function ${exportName}(...) in ${url.pathname}`;
      } else {
        body = body.replace(exportDecl, `function __real_${exportName}(`);
        body += `\nexport function ${exportName}() {\n  throw new WebAssembly.RuntimeError("unreachable");\n}\n`;
      }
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
      body,
    });
  });

  return {
    initialUrls,
    reloadUrls,
    getRouteError: () => routeError,
  };
}

test.describe("Lumen docs & playground browser E2E", () => {
  test("runs a zero-argument cell without user-added main inline and in Playground (single & multi entry)", async ({
    page,
  }) => {
    const errors = attachErrorGuard(page);

    await page.goto("/learn/tutorial/data-structures");

    // 1. Single zero-arg cell: cell example() -> Person
    const exampleBlock = lumenBlockContaining(page, "cell example() -> Person");
    await expect(exampleBlock).toHaveAttribute("data-lumen-status", "runnable", {
      timeout: 20_000,
    });
    await expect(exampleBlock).toHaveAttribute("data-lumen-entry", "example");

    const runExampleBtn = exampleBlock.locator(".lumen-toolbar-btn", {
      hasText: "Run example()",
    });
    await expect(runExampleBtn).toBeVisible();
    await runExampleBtn.click();

    const inlineOutput = exampleBlock.locator(".lumen-inline-output");
    await expect(inlineOutput).toHaveClass(/success/);
    await expect(inlineOutput).toContainText("Alice");
    await expect(inlineOutput).toContainText("Boston");

    // Handoff to Playground preserving discovered entry cell
    await exampleBlock
      .locator(".lumen-toolbar-btn", { hasText: "Playground" })
      .click();
    await page.waitForURL(/\/playground/);
    await waitForPlaygroundReady(page);

    await expect(page.locator(".wasm-playground .cm-content")).toContainText(
      "cell example()",
    );
    await expect(page.locator(".wasm-playground .entry-pill")).toContainText(
      "Entry: example()",
    );

    await page.locator(".wasm-playground button", { hasText: "Run" }).click();
    const pgOutput = page.locator(".playground-console .output");
    await expect(pgOutput).toHaveClass(/ok/);
    await expect(pgOutput).toContainText("Alice");
    await expect(pgOutput).toContainText("Boston");

    // Verify origin back-link navigates back to the originating doc page
    const originLink = page.locator(".wasm-playground .origin-link");
    await expect(originLink).toBeVisible();
    await originLink.click();
    await page.waitForURL(/\/learn\/tutorial\/data-structures/);

    // 2. Multi zero-arg cells: default_config & custom_config
    const configBlock = lumenBlockContaining(page, "cell custom_config() -> Config");
    await expect(configBlock).toHaveAttribute("data-lumen-status", "runnable", {
      timeout: 20_000,
    });
    await expect(configBlock).toHaveAttribute(
      "data-lumen-entry",
      "default_config",
    );

    await configBlock
      .locator(".lumen-toolbar-btn", { hasText: "Playground" })
      .click();
    await page.waitForURL(/\/playground/);
    await waitForPlaygroundReady(page);

    const entrySelect = page.locator("#entry-cell-select");
    await expect(entrySelect).toBeVisible();
    await entrySelect.selectOption("custom_config");

    await page.locator(".wasm-playground button", { hasText: "Run" }).click();
    await expect(pgOutput).toHaveClass(/ok/);
    await expect(pgOutput).toContainText("api.example.com");
    await expect(pgOutput).toContainText("443");

    expect(errors).toEqual([]);
  });

  test("runs top-level expression snippets without user-added main and handles random() without WASM trap", async ({
    page,
  }) => {
    const errors = attachErrorGuard(page);

    await page.goto("/api/builtins");

    const mapBlock = lumenBlockContaining(page, "map([1, 2, 3], fn(x) => x * 2)");
    await expect(mapBlock).toHaveAttribute("data-lumen-status", "runnable", {
      timeout: 20_000,
    });

    await mapBlock.locator(".lumen-toolbar-btn", { hasText: "Run" }).click();
    const mapOutput = mapBlock.locator(".lumen-inline-output");
    await expect(mapOutput).toHaveClass(/success/);
    await expect(mapOutput).toContainText("[2, 4, 6]");

    // Regression guard: random() must not panic/trap in wasm32-unknown-unknown
    const randomBlock = lumenBlockContaining(page, "random_int(1, 10)");
    await expect(randomBlock).toHaveAttribute("data-lumen-status", "runnable", {
      timeout: 20_000,
    });
    await randomBlock.locator(".lumen-toolbar-btn", { hasText: "Run" }).click();
    const randomOutput = randomBlock.locator(".lumen-inline-output");
    await expect(randomOutput).toHaveClass(/success/);
    await expect(randomOutput.locator(".lumen-inline-output-body")).toHaveText(
      /^(?:[1-9]|10)$/,
    );

    expect(errors).toEqual([]);
  });

  test("runs complete examples with cell main(), captures print() stdout, and runs playground examples", async ({
    page,
  }, testInfo) => {
    const errors = attachErrorGuard(page);

    await page.goto("/examples/hello-world");

    const helloBlock = lumenBlockContaining(page, 'return "Hello, World!"');
    await expect(helloBlock).toHaveAttribute("data-lumen-status", "runnable", {
      timeout: 20_000,
    });
    await helloBlock.locator(".lumen-toolbar-btn", { hasText: "Run" }).click();
    const helloOut = helloBlock.locator(".lumen-inline-output");
    await expect(helloOut).toHaveClass(/success/);
    await expect(helloOut).toContainText("Hello, World!");

    // print() stdout capture when cell main() -> Null
    const printBlock = lumenBlockContaining(page, 'print("What is your name?")');
    await expect(printBlock).toHaveAttribute("data-lumen-status", "runnable", {
      timeout: 20_000,
    });
    await printBlock.locator(".lumen-toolbar-btn", { hasText: "Run" }).click();
    const printOut = printBlock.locator(".lumen-inline-output");
    await expect(printOut).toHaveClass(/success/);
    await expect(printOut).toContainText("What is your name?");
    await expect(printOut).toContainText("Hello, World!");

    // Built-in examples & Quick Examples on /playground
    await page.goto("/playground");
    await waitForPlaygroundReady(page);

    const isPhone = testInfo.project.name === "phone";
    if (isPhone) {
      await page.locator("#mobile-example-select").selectOption("fibonacci");
    } else {
      await page
        .locator(".playground-sidebar .example-item", { hasText: "Fibonacci" })
        .click();
    }

    await page.locator(".wasm-playground button", { hasText: "Run" }).click();
    const pgOutput = page.locator(".playground-console .output");
    await expect(pgOutput).toHaveClass(/ok/);
    await expect(pgOutput).toContainText("610");

    if (isPhone) {
      await page.locator("#mobile-example-select").selectOption("error");
    } else {
      await page
        .locator(".playground-sidebar .example-item", {
          hasText: "Error Handling",
        })
        .click();
    }

    await page.locator(".wasm-playground button", { hasText: "Run" }).click();
    await expect(pgOutput).toHaveClass(/ok/);
    await expect(pgOutput).toContainText("10/0: Division by zero");
    await expect(pgOutput).toContainText("10/2 = 5");

    // Quick Example: Records with Constraints (verifies let mut sum fix)
    const constraintsCard = page
      .locator(".example-block")
      .filter({ hasText: "Records with Constraints" });
    await constraintsCard.locator(".try-button").click();
    await expect(page.locator(".wasm-playground .cm-content")).toContainText(
      "record Product",
    );
    await page.locator(".wasm-playground button", { hasText: "Run" }).click();
    await expect(pgOutput).toHaveClass(/ok/);
    await expect(pgOutput).toContainText("2.25");

    expect(errors).toEqual([]);
  });

  test("labels non-runnable fragments, tool blocks, and incomplete snippets with clear diagnostics", async ({
    page,
  }) => {
    const errors = attachErrorGuard(page);

    await page.goto("/learn/tour");

    // 1. Library fragment (parameterized cell)
    const greetBlock = lumenBlockContaining(page, "cell greet(name: String) -> String");
    await expect(greetBlock).toHaveAttribute("data-lumen-status", "fragment", {
      timeout: 20_000,
    });
    await expect(
      greetBlock.locator(".lumen-toolbar-btn", { hasText: /^Run/ }),
    ).toHaveCount(0);

    await greetBlock.locator(".lumen-toolbar-btn", { hasText: "Check" }).click();
    const greetOut = greetBlock.locator(".lumen-inline-output");
    await expect(greetOut).toHaveClass(/success/);
    await expect(greetOut).toContainText("greet");
    await expect(greetOut).toContainText("main()");

    await greetBlock
      .locator(".lumen-toolbar-btn", { hasText: "Playground" })
      .click();
    await page.waitForURL(/\/playground/);
    await waitForPlaygroundReady(page);

    await expect(page.locator(".wasm-playground .entry-pill")).toContainText(
      "Fragment",
    );
    await page.locator(".wasm-playground button", { hasText: "Run" }).click();
    const pgOutput = page.locator(".playground-console .output");
    await expect(pgOutput).toHaveClass(/error/);
    await expect(pgOutput).toContainText("greet");
    await expect(pgOutput).toContainText("main()");
    await expect(pgOutput).not.toContainText("UndefinedCell");

    await page.locator(".wasm-playground button", { hasText: "Check" }).click();
    await expect(pgOutput).toHaveClass(/ok/);
    await expect(pgOutput).toContainText("Type-check OK");

    // 2. Incomplete fragment (references undefined variable)
    await page.goto("/learn/tour");
    const destructBlock = lumenBlockContaining(
      page,
      "let Point(x, y) = my_point",
    );
    await expect(destructBlock).toHaveAttribute(
      "data-lumen-status",
      "non_runnable",
      { timeout: 20_000 },
    );
    await expect(
      destructBlock.locator(".lumen-toolbar-btn", { hasText: /^Run/ }),
    ).toHaveCount(0);

    await destructBlock
      .locator(".lumen-toolbar-btn", { hasText: "Check" })
      .click();
    const destructOut = destructBlock.locator(".lumen-inline-output");
    await expect(destructOut).toHaveClass(/error/);
    await expect(destructOut).toContainText("my_point");

    // 3. Home page (layout: home) mounts CodeBlockRunner and labels tool block
    await page.goto("/");
    const toolBlock = lumenBlockContaining(page, "use tool llm.chat as Chat");
    await expect(toolBlock).toHaveAttribute(
      "data-lumen-status",
      "requires_tools",
      { timeout: 20_000 },
    );
    await expect(
      toolBlock.locator(".lumen-toolbar-btn", { hasText: /^Run/ }),
    ).toHaveCount(0);

    expect(errors).toEqual([]);
  });

  test("preserves responsive layout without horizontal overflow and keeps existing docs links working", async ({
    page,
  }) => {
    const errors = attachErrorGuard(page);

    for (const route of [
      "/",
      "/playground",
      "/guide/wasm-browser",
      "/learn/tutorial/data-structures",
      "/learn/tour",
      "/examples/hello-world",
      "/api/builtins",
    ]) {
      await page.goto(route);
      await page.waitForLoadState("networkidle");

      if (route === "/playground" || route === "/guide/wasm-browser") {
        await waitForPlaygroundReady(page);
      }

      const overflow = await page.evaluate(() => ({
        scrollWidth: document.documentElement.scrollWidth,
        innerWidth: window.innerWidth,
      }));
      expect(
        overflow.scrollWidth,
        `Unexpected horizontal overflow on ${route}`,
      ).toBeLessThanOrEqual(overflow.innerWidth + 1);
    }

    // Verify existing playground "More Examples" link navigates cleanly
    await page.goto("/playground");
    await waitForPlaygroundReady(page);
    await page
      .locator('.VPPage a[href$="/examples/hello-world"]')
      .first()
      .click();
    await page.waitForURL(/\/examples\/hello-world/);
    await expect(
      lumenBlockContaining(page, 'return "Hello, World!"'),
    ).toHaveAttribute("data-lumen-status", "runnable", { timeout: 20_000 });

    expect(errors).toEqual([]);
  });

  test("surfaces clean browser-only diagnostics for timestamp() and hrtime() and recovers for normal examples", async ({
    page,
  }, testInfo) => {
    const errors = attachErrorGuard(page);

    const timestampProgram = [
      "cell main() -> Float",
      "  return timestamp()",
      "end",
    ].join("\n");
    const hrtimeProgram = [
      "cell main() -> Int",
      "  return hrtime()",
      "end",
    ].join("\n");

    await page.goto(`/playground${encodePlaygroundHash(timestampProgram)}`);
    await waitForPlaygroundReady(page);
    await expect(page.locator(".wasm-playground .cm-content")).toContainText(
      "timestamp()",
    );

    const runBtn = page.locator(".wasm-playground button", { hasText: "Run" });
    const pgOutput = page.locator(".playground-console .output");

    await runBtn.click();
    await expect(pgOutput).toHaveClass(/error/);
    await expect(pgOutput).toContainText(
      "not available in browser WASM without a host clock",
    );
    await expect(pgOutput).toContainText("timestamp()");
    await expect(runBtn).toBeEnabled();

    // Separately run hrtime() in the same playground session
    await page.evaluate((hash) => {
      window.location.hash = hash;
    }, encodePlaygroundHash(hrtimeProgram));
    await expect(page.locator(".wasm-playground .cm-content")).toContainText(
      "hrtime()",
    );
    await expect(pgOutput).toHaveClass(/neutral/);

    await runBtn.click();
    await expect(pgOutput).toHaveClass(/error/);
    await expect(pgOutput).toContainText(
      "not available in browser WASM without a host clock",
    );
    await expect(pgOutput).toContainText("hrtime()");
    await expect(runBtn).toBeEnabled();

    // Immediately run the normal Hello World example afterward
    const isPhone = testInfo.project.name === "phone";
    if (isPhone) {
      await page.locator("#mobile-example-select").selectOption("hello");
    } else {
      await page
        .locator(".playground-sidebar .example-item", {
          hasText: "Hello World",
        })
        .click();
    }
    await expect(page.locator(".wasm-playground .cm-content")).toContainText(
      'return "Hello, World!"',
    );

    await runBtn.click();
    await expect(pgOutput).toHaveClass(/ok/);
    await expect(pgOutput).toContainText("Hello, World!");
    await expect(runBtn).toBeEnabled();

    expect(errors).toEqual([]);
  });

  test("handles thrown WASM run_snippet export cleanly and recovers via ?reload= on retry", async ({
    page,
  }) => {
    const errors = attachErrorGuard(page);
    const tracker = await installFaultingWasmExportRoute(page, "run_snippet");

    await page.goto("/playground");
    await waitForPlaygroundReady(page);
    expect(tracker.getRouteError()).toBeNull();
    expect(tracker.initialUrls.length).toBeGreaterThanOrEqual(1);
    expect(tracker.reloadUrls).toEqual([]);

    const runBtn = page.locator(".wasm-playground button", { hasText: "Run" });
    const checkBtn = page.locator(".wasm-playground button", {
      hasText: "Check",
    });
    const pgOutput = page.locator(".playground-console .output");
    const statusIndicator = page.locator(".wasm-playground .status-indicator");

    // First click hits thrown WebAssembly.RuntimeError("unreachable")
    await runBtn.click();
    await expect(pgOutput).toHaveClass(/error/);
    await expect(pgOutput).toContainText("WASM runtime error during run_snippet");
    await expect(pgOutput).toContainText("unreachable");
    await expect(pgOutput).toContainText("retry");
    await expect(statusIndicator).toContainText("WASM runtime fault");
    await expect(runBtn).toBeEnabled();
    await expect(checkBtn).toBeEnabled();
    expect(tracker.reloadUrls).toEqual([]);
    expect(errors).toEqual([]);

    // Second click reloads a fresh WASM module via ?reload= and runs real code
    await runBtn.click();
    await expect(pgOutput).toHaveClass(/ok/, { timeout: 20_000 });
    await expect(pgOutput).toContainText("Hello, World!");
    await expect(statusIndicator).toContainText("Ready (lumen-wasm v");
    await expect(runBtn).toBeEnabled();
    expect(tracker.reloadUrls.length).toBeGreaterThanOrEqual(1);
    expect(tracker.reloadUrls[0]).toMatch(/\?reload=\d+/);
    expect(errors).toEqual([]);
  });

  test("handles thrown WASM check export cleanly and recovers via ?reload= on retry", async ({
    page,
  }) => {
    const errors = attachErrorGuard(page);
    const tracker = await installFaultingWasmExportRoute(page, "check");

    await page.goto("/playground");
    await waitForPlaygroundReady(page);
    expect(tracker.getRouteError()).toBeNull();
    expect(tracker.initialUrls.length).toBeGreaterThanOrEqual(1);
    expect(tracker.reloadUrls).toEqual([]);

    const runBtn = page.locator(".wasm-playground button", { hasText: "Run" });
    const checkBtn = page.locator(".wasm-playground button", {
      hasText: "Check",
    });
    const pgOutput = page.locator(".playground-console .output");
    const statusIndicator = page.locator(".wasm-playground .status-indicator");

    // First click hits thrown WebAssembly.RuntimeError("unreachable")
    await checkBtn.click();
    await expect(pgOutput).toHaveClass(/error/);
    await expect(pgOutput).toContainText("WASM runtime error during check");
    await expect(pgOutput).toContainText("unreachable");
    await expect(pgOutput).toContainText("retry");
    await expect(statusIndicator).toContainText("WASM runtime fault");
    await expect(checkBtn).toBeEnabled();
    await expect(runBtn).toBeEnabled();
    expect(tracker.reloadUrls).toEqual([]);
    expect(errors).toEqual([]);

    // Second click reloads a fresh WASM module via ?reload= and type-checks cleanly
    await checkBtn.click();
    await expect(pgOutput).toHaveClass(/ok/, { timeout: 20_000 });
    await expect(pgOutput).toContainText("Type-check OK");
    await expect(statusIndicator).toContainText("Ready (lumen-wasm v");
    await expect(checkBtn).toBeEnabled();
    expect(tracker.reloadUrls.length).toBeGreaterThanOrEqual(1);
    expect(tracker.reloadUrls[0]).toMatch(/\?reload=\d+/);
    expect(errors).toEqual([]);
  });
});
