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

function isPhoneProject(projectName: string): boolean {
  return projectName.includes("phone");
}

function encodePlaygroundHash(code: string): string {
  return `#code=${Buffer.from(code, "utf8").toString("base64url")}`;
}

async function assertNotTruncatedNoOverflow(
  locator: Locator,
  page: Page,
  label: string,
) {
  await expect(locator).toBeVisible();
  const metrics = await locator.evaluate((el) => {
    const style = getComputedStyle(el);
    return {
      whiteSpace: style.whiteSpace,
      textOverflow: style.textOverflow,
      scrollWidth: el.scrollWidth,
      clientWidth: el.clientWidth,
      docScrollWidth: document.documentElement.scrollWidth,
      innerWidth: window.innerWidth,
    };
  });
  expect(
    metrics.clientWidth,
    `${label} should have laid-out width`,
  ).toBeGreaterThan(0);
  expect(
    metrics.whiteSpace,
    `${label} should wrap instead of nowrap`,
  ).not.toBe("nowrap");
  expect(
    metrics.textOverflow,
    `${label} should not clip with ellipsis`,
  ).not.toBe("ellipsis");
  expect(
    metrics.scrollWidth,
    `${label} should not overflow its container horizontally`,
  ).toBeLessThanOrEqual(metrics.clientWidth + 1);
  expect(
    metrics.docScrollWidth,
    `Unexpected horizontal page overflow while rendering ${label}`,
  ).toBeLessThanOrEqual(metrics.innerWidth + 1);
}

async function toggleVitePressAppearance(page: Page) {
  const beforeDark = await page.evaluate(() =>
    document.documentElement.classList.contains("dark"),
  );
  const desktopSwitch = page.locator(
    ".VPNavBarAppearance button.VPSwitchAppearance",
  );
  if (await desktopSwitch.isVisible()) {
    await desktopSwitch.click();
  } else {
    const hamburger = page.locator("button.VPNavBarHamburger");
    await expect(hamburger).toBeVisible();
    await hamburger.click();
    const mobileSwitch = page.locator(
      ".VPNavScreenAppearance button.VPSwitchAppearance",
    );
    await expect(mobileSwitch).toBeVisible();
    await mobileSwitch.click();
    await hamburger.click();
    await expect(page.locator(".VPNavScreen")).toBeHidden();
  }

  await expect
    .poll(() =>
      page.evaluate(() => document.documentElement.classList.contains("dark")),
    )
    .toBe(!beforeDark);
}

async function measurePlaygroundContrast(page: Page) {
  return page.evaluate(() => {
    type Rgba = [number, number, number, number];

    function parseColor(input: string): Rgba {
      const m = input.match(
        /rgba?\(\s*([\d.]+)[,\s]+([\d.]+)[,\s]+([\d.]+)(?:[\s,/]+([\d.]+%?))?\s*\)/i,
      );
      if (!m) return [0, 0, 0, 0];
      const r = Number(m[1]);
      const g = Number(m[2]);
      const b = Number(m[3]);
      let a = 1;
      if (m[4] !== undefined) {
        a = m[4].endsWith("%") ? parseFloat(m[4]) / 100 : Number(m[4]);
      }
      return [r, g, b, Math.max(0, Math.min(1, a))];
    }

    function compositeOver(fg: Rgba, bg: [number, number, number]): [number, number, number] {
      const a = fg[3];
      return [
        fg[0] * a + bg[0] * (1 - a),
        fg[1] * a + bg[1] * (1 - a),
        fg[2] * a + bg[2] * (1 - a),
      ];
    }

    function resolveEffectiveBackground(el: Element): [number, number, number] {
      const layers: Rgba[] = [];
      let cur: Element | null = el;
      while (cur) {
        layers.push(parseColor(getComputedStyle(cur).backgroundColor));
        cur = cur.parentElement;
      }
      let rgb: [number, number, number] = [255, 255, 255];
      for (let i = layers.length - 1; i >= 0; i--) {
        if (layers[i][3] > 0) {
          rgb = compositeOver(layers[i], rgb);
        }
      }
      return rgb;
    }

    function relativeLuminance([r, g, b]: [number, number, number]): number {
      const toLinear = (channel: number) => {
        const s = channel / 255;
        return s <= 0.04045 ? s / 12.92 : Math.pow((s + 0.055) / 1.055, 2.4);
      };
      return 0.2126 * toLinear(r) + 0.7152 * toLinear(g) + 0.0722 * toLinear(b);
    }

    function contrastRatio(
      fgRgb: [number, number, number],
      bgRgb: [number, number, number],
    ): number {
      const l1 = relativeLuminance(fgRgb);
      const l2 = relativeLuminance(bgRgb);
      return (Math.max(l1, l2) + 0.05) / (Math.min(l1, l2) + 0.05);
    }

    function measureElement(selector: string) {
      const el = document.querySelector(selector);
      if (!el) return null;
      const bg = resolveEffectiveBackground(el);
      const fg = compositeOver(parseColor(getComputedStyle(el).color), bg);
      return {
        ratio: contrastRatio(fg, bg),
        fg: fg.map((v) => Math.round(v)),
        bg: bg.map((v) => Math.round(v)),
      };
    }

    const editorEl = document.querySelector(".wasm-playground .cm-editor");
    const editorBg = editorEl
      ? resolveEffectiveBackground(editorEl)
      : ([255, 255, 255] as [number, number, number]);

    const tokenSpans = Array.from(
      document.querySelectorAll(".wasm-playground .cm-content .cm-line span"),
    ).filter((span) => (span.textContent ?? "").trim().length > 0);

    const syntaxTokens = tokenSpans.map((span) => {
      const bg = resolveEffectiveBackground(span);
      const fg = compositeOver(parseColor(getComputedStyle(span).color), bg);
      return {
        text: (span.textContent ?? "").trim(),
        ratio: contrastRatio(fg, bg),
        fg: fg.map((v) => Math.round(v)),
        bg: bg.map((v) => Math.round(v)),
      };
    });

    const gutterEl =
      Array.from(
        document.querySelectorAll(
          ".wasm-playground .cm-lineNumbers .cm-gutterElement:not(.cm-activeLineGutter)",
        ),
      ).find((el) => (el.textContent ?? "").trim().length > 0) ??
      Array.from(
        document.querySelectorAll(".wasm-playground .cm-lineNumbers .cm-gutterElement"),
      ).find((el) => (el.textContent ?? "").trim().length > 0);
    const gutter = gutterEl
      ? (() => {
          const bg = resolveEffectiveBackground(gutterEl);
          const fg = compositeOver(parseColor(getComputedStyle(gutterEl).color), bg);
          return {
            ratio: contrastRatio(fg, bg),
            fg: fg.map((v) => Math.round(v)),
            bg: bg.map((v) => Math.round(v)),
          };
        })()
      : null;

    const activeLineGutterEl = Array.from(
      document.querySelectorAll(".wasm-playground .cm-lineNumbers .cm-activeLineGutter"),
    ).find((el) => (el.textContent ?? "").trim().length > 0);
    const activeLineGutter = activeLineGutterEl
      ? (() => {
          const bg = resolveEffectiveBackground(activeLineGutterEl);
          const fg = compositeOver(
            parseColor(getComputedStyle(activeLineGutterEl).color),
            bg,
          );
          return {
            ratio: contrastRatio(fg, bg),
            fg: fg.map((v) => Math.round(v)),
            bg: bg.map((v) => Math.round(v)),
          };
        })()
      : null;

    return {
      isDark: document.documentElement.classList.contains("dark"),
      editorBgLuminance: relativeLuminance(editorBg),
      cmContent: measureElement(".wasm-playground .cm-content"),
      gutter,
      activeLineGutter,
      syntaxTokens,
      runButton: measureElement(".wasm-playground .btn-primary"),
      checkButton: measureElement(".wasm-playground .btn-ghost"),
      statusText: measureElement(".wasm-playground .status-indicator .status-text"),
      entryPill: measureElement(".wasm-playground .entry-pill"),
      consoleOutput: measureElement(".wasm-playground .playground-console .output"),
    };
  });
}

async function measureSelectorContrast(page: Page, selector: string) {
  return page.evaluate((sel) => {
    type Rgba = [number, number, number, number];

    function parseColor(input: string): Rgba {
      const m = input.match(
        /rgba?\(\s*([\d.]+)[,\s]+([\d.]+)[,\s]+([\d.]+)(?:[\s,/]+([\d.]+%?))?\s*\)/i,
      );
      if (!m) return [0, 0, 0, 0];
      const r = Number(m[1]);
      const g = Number(m[2]);
      const b = Number(m[3]);
      let a = 1;
      if (m[4] !== undefined) {
        a = m[4].endsWith("%") ? parseFloat(m[4]) / 100 : Number(m[4]);
      }
      return [r, g, b, Math.max(0, Math.min(1, a))];
    }

    function compositeOver(fg: Rgba, bg: [number, number, number]): [number, number, number] {
      const a = fg[3];
      return [
        fg[0] * a + bg[0] * (1 - a),
        fg[1] * a + bg[1] * (1 - a),
        fg[2] * a + bg[2] * (1 - a),
      ];
    }

    function resolveEffectiveBackground(el: Element): [number, number, number] {
      const layers: Rgba[] = [];
      let cur: Element | null = el;
      while (cur) {
        layers.push(parseColor(getComputedStyle(cur).backgroundColor));
        cur = cur.parentElement;
      }
      let rgb: [number, number, number] = [255, 255, 255];
      for (let i = layers.length - 1; i >= 0; i--) {
        if (layers[i][3] > 0) {
          rgb = compositeOver(layers[i], rgb);
        }
      }
      return rgb;
    }

    function relativeLuminance([r, g, b]: [number, number, number]): number {
      const toLinear = (channel: number) => {
        const s = channel / 255;
        return s <= 0.04045 ? s / 12.92 : Math.pow((s + 0.055) / 1.055, 2.4);
      };
      return 0.2126 * toLinear(r) + 0.7152 * toLinear(g) + 0.0722 * toLinear(b);
    }

    const el = document.querySelector(sel);
    if (!el) return null;
    const bg = resolveEffectiveBackground(el);
    const fg = compositeOver(parseColor(getComputedStyle(el).color), bg);
    const l1 = relativeLuminance(fg);
    const l2 = relativeLuminance(bg);
    return {
      isDark: document.documentElement.classList.contains("dark"),
      ratio: (Math.max(l1, l2) + 0.05) / (Math.min(l1, l2) + 0.05),
      fg: fg.map((v) => Math.round(v)),
      bg: bg.map((v) => Math.round(v)),
    };
  }, selector);
}

async function focusViaKeyboard(
  page: Page,
  adjacentBtn: Locator,
  targetBtn: Locator,
) {
  const isTargetActive = () =>
    targetBtn.evaluate((el) => document.activeElement === el);

  await adjacentBtn.focus();
  await page.keyboard.press("Shift+Tab");
  if (!(await isTargetActive())) {
    await adjacentBtn.focus();
    await page.keyboard.press("Alt+Shift+Tab");
  }
  await expect.poll(isTargetActive).toBe(true);
}

async function assertVisibleFocusIndicator(locator: Locator, label: string) {
  const style = await locator.evaluate((el) => {
    const cs = getComputedStyle(el);
    return {
      matchesFocusVisible: el.matches(":focus-visible"),
      outlineStyle: cs.outlineStyle,
      outlineWidth: parseFloat(cs.outlineWidth) || 0,
      boxShadow: cs.boxShadow,
    };
  });
  expect(
    style.matchesFocusVisible,
    `${label} should match :focus-visible`,
  ).toBe(true);
  const hasOutline = style.outlineStyle !== "none" && style.outlineWidth >= 2;
  const hasBoxShadow = style.boxShadow !== "none" && style.boxShadow !== "";
  expect(
    hasOutline || hasBoxShadow,
    `${label} should render a visible focus indicator (got ${JSON.stringify(style)})`,
  ).toBe(true);
}

async function installOneShotInspectFaultRoute(page: Page) {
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
      const exportDecl = /export\s+function\s+inspect\s*\(/;
      if (!exportDecl.test(body)) {
        routeError = `Expected export function inspect(...) in ${url.pathname}`;
      } else {
        body = body.replace(exportDecl, "function __real_inspect(");
        body += `\nlet __lumenInspectOneShotFaulted = false;\nexport function inspect(source) {\n  if (!__lumenInspectOneShotFaulted) {\n    __lumenInspectOneShotFaulted = true;\n    throw new WebAssembly.RuntimeError("unreachable");\n  }\n  return __real_inspect(source);\n}\n`;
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

    const isPhone = isPhoneProject(testInfo.project.name);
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
    const isPhone = isPhoneProject(testInfo.project.name);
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
    await assertNotTruncatedNoOverflow(
      statusIndicator.locator(".status-text"),
      page,
      "playground fault status copy",
    );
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

  test("enforces WCAG AA contrast (>= 4.5:1) in both light and dark modes via the VitePress theme toggle", async ({
    page,
  }) => {
    const errors = attachErrorGuard(page);
    const contrastSample = [
      "# WCAG contrast check",
      "cell main() -> String",
      "  let active = true",
      "  let total = 40 + 2",
      '  return join(["ok", to_string(total), to_string(active)], ":")',
      "end",
    ].join("\n");

    await page.goto(`/playground${encodePlaygroundHash(contrastSample)}`);
    await waitForPlaygroundReady(page);
    await expect(page.locator(".wasm-playground .cm-content")).toContainText(
      "WCAG contrast check",
    );

    const assertModeContrast = async (expectedDark: boolean, label: string) => {
      await expect
        .poll(async () => {
          const m = await measurePlaygroundContrast(page);
          return (
            m.isDark === expectedDark &&
            (expectedDark ? m.editorBgLuminance < 0.1 : m.editorBgLuminance > 0.7)
          );
        })
        .toBe(true);

      const m = await measurePlaygroundContrast(page);
      expect(m.isDark, `${label}: html.dark state`).toBe(expectedDark);
      expect(m.cmContent, `${label}: .cm-content present`).not.toBeNull();
      expect(
        m.cmContent!.ratio,
        `${label}: .cm-content contrast (${JSON.stringify(m.cmContent)})`,
      ).toBeGreaterThanOrEqual(4.5);

      expect(m.gutter, `${label}: gutter present`).not.toBeNull();
      expect(
        m.gutter!.ratio,
        `${label}: gutter contrast (${JSON.stringify(m.gutter)})`,
      ).toBeGreaterThanOrEqual(4.5);

      expect(
        m.activeLineGutter,
        `${label}: .cm-activeLineGutter present`,
      ).not.toBeNull();
      expect(
        m.activeLineGutter!.ratio,
        `${label}: .cm-activeLineGutter contrast (${JSON.stringify(m.activeLineGutter)})`,
      ).toBeGreaterThanOrEqual(4.5);

      expect(
        m.syntaxTokens.length,
        `${label}: expected tokenized CodeMirror spans`,
      ).toBeGreaterThanOrEqual(6);
      for (const token of m.syntaxTokens) {
        expect(
          token.ratio,
          `${label}: syntax token "${token.text}" contrast (${JSON.stringify(token)})`,
        ).toBeGreaterThanOrEqual(4.5);
      }

      for (const [name, sample] of [
        ["Run button", m.runButton],
        ["Check button", m.checkButton],
        ["Status text", m.statusText],
        ["Entry pill", m.entryPill],
        ["Console output", m.consoleOutput],
      ] as const) {
        expect(sample, `${label}: ${name} present`).not.toBeNull();
        expect(
          sample!.ratio,
          `${label}: ${name} contrast (${JSON.stringify(sample)})`,
        ).toBeGreaterThanOrEqual(4.5);
      }
    };

    const initialDark = await page.evaluate(() =>
      document.documentElement.classList.contains("dark"),
    );

    // 1. Measure initial mode (default light mode)
    await assertModeContrast(initialDark, initialDark ? "initial-dark" : "initial-light");

    // 2. Toggle via the real VitePress appearance switch and run real WASM code
    await toggleVitePressAppearance(page);
    await page.locator(".wasm-playground button", { hasText: "Run" }).click();
    await expect(page.locator(".playground-console .output")).toHaveClass(/ok/);
    await expect(page.locator(".playground-console .output")).toContainText(
      "ok:42:true",
    );
    await assertModeContrast(
      !initialDark,
      !initialDark ? "toggled-dark" : "toggled-light",
    );

    // 3. Toggle back to verify live round-trip theme switching
    await toggleVitePressAppearance(page);
    await assertModeContrast(
      initialDark,
      initialDark ? "restored-dark" : "restored-light",
    );

    // 4. Verify VitePress Home hero primary CTA (.VPButton.brand) contrast in both light & dark modes
    await page.goto("/");
    await expect(page.locator(".VPButton.brand").first()).toBeVisible();
    const homeInitialCta = await measureSelectorContrast(page, ".VPButton.brand");
    expect(homeInitialCta, "home hero .VPButton.brand present").not.toBeNull();
    expect(
      homeInitialCta!.ratio,
      `home hero .VPButton.brand initial contrast (${JSON.stringify(homeInitialCta)})`,
    ).toBeGreaterThanOrEqual(4.5);

    await toggleVitePressAppearance(page);
    const homeToggledCta = await measureSelectorContrast(page, ".VPButton.brand");
    expect(homeToggledCta, "home hero .VPButton.brand present after toggle").not.toBeNull();
    expect(
      homeToggledCta!.ratio,
      `home hero .VPButton.brand toggled contrast (${JSON.stringify(homeToggledCta)})`,
    ).toBeGreaterThanOrEqual(4.5);

    // Restore original appearance preference
    await toggleVitePressAppearance(page);

    expect(errors).toEqual([]);
  });

  test("supports keyboard-only activation and visible focus for ExampleBlock and Playground terminal controls", async ({
    page,
  }) => {
    const errors = attachErrorGuard(page);

    await page.goto("/playground");
    await waitForPlaygroundReady(page);

    // 1. WasmPlayground collapsible terminal header toggle
    const consoleToggle = page.locator(".wasm-playground .console-toggle");
    const clearBtn = page.locator(
      '.wasm-playground button[aria-label="Clear terminal output"]',
    );
    await expect(consoleToggle).toBeVisible();
    expect(await consoleToggle.evaluate((el) => el.tagName)).toBe("BUTTON");
    await expect(consoleToggle).toHaveAttribute("type", "button");
    await expect(consoleToggle).toHaveAttribute("aria-expanded", "true");
    const consoleControlsId = await consoleToggle.getAttribute("aria-controls");
    expect(consoleControlsId).toBeTruthy();
    const consoleBody = page.locator(`[id="${consoleControlsId}"]`);
    await expect(consoleBody).toBeVisible();

    await focusViaKeyboard(page, clearBtn, consoleToggle);
    await assertVisibleFocusIndicator(consoleToggle, "Playground terminal toggle");

    await page.keyboard.press("Enter");
    await expect(consoleToggle).toHaveAttribute("aria-expanded", "false");
    await expect(consoleBody).toBeHidden();

    await page.keyboard.press("Space");
    await expect(consoleToggle).toHaveAttribute("aria-expanded", "true");
    await expect(consoleBody).toBeVisible();

    await page.keyboard.press("Space");
    await expect(consoleToggle).toHaveAttribute("aria-expanded", "false");
    await expect(consoleBody).toBeHidden();

    await page.keyboard.press("Enter");
    await expect(consoleToggle).toHaveAttribute("aria-expanded", "true");
    await expect(consoleBody).toBeVisible();

    // 2. Collapsible ExampleBlock header toggle (Fibonacci starts collapsed)
    const fibBlock = page
      .locator(".example-block")
      .filter({ hasText: "Fibonacci" });
    const fibToggle = fibBlock.locator(".example-toggle");
    const fibTryBtn = fibBlock.locator(".try-button");
    await expect(fibToggle).toBeVisible();
    expect(await fibToggle.evaluate((el) => el.tagName)).toBe("BUTTON");
    await expect(fibToggle).toHaveAttribute("type", "button");
    await expect(fibToggle).toHaveAttribute("aria-expanded", "false");
    const fibControlsId = await fibToggle.getAttribute("aria-controls");
    expect(fibControlsId).toBeTruthy();
    const fibContent = page.locator(`[id="${fibControlsId}"]`);
    await expect(fibContent).toBeHidden();

    await focusViaKeyboard(page, fibTryBtn, fibToggle);
    await assertVisibleFocusIndicator(fibToggle, "ExampleBlock header toggle");

    await page.keyboard.press("Enter");
    await expect(fibToggle).toHaveAttribute("aria-expanded", "true");
    await expect(fibContent).toBeVisible();

    await page.keyboard.press("Space");
    await expect(fibToggle).toHaveAttribute("aria-expanded", "false");
    await expect(fibContent).toBeHidden();

    await page.keyboard.press("Space");
    await expect(fibToggle).toHaveAttribute("aria-expanded", "true");
    await expect(fibContent).toBeVisible();

    await page.keyboard.press("Enter");
    await expect(fibToggle).toHaveAttribute("aria-expanded", "false");
    await expect(fibContent).toBeHidden();

    expect(errors).toEqual([]);
  });

  test("executes real WASM Check/Run across classifications, persists #code= across reload, and syncs mobile example picker", async ({
    page,
  }, testInfo) => {
    const errors = attachErrorGuard(page);
    const isPhone = isPhoneProject(testInfo.project.name);

    // 1. Saved #code= deep link + Check + Run + persistence across reload (no fault injection)
    const deepLinkCode = [
      "cell main() -> Int",
      "  return 6 * 7",
      "end",
    ].join("\n");
    await page.goto(`/playground${encodePlaygroundHash(deepLinkCode)}`);
    await waitForPlaygroundReady(page);
    await expect(page.locator(".wasm-playground .cm-content")).toContainText(
      "return 6 * 7",
    );
    await expect(page.locator(".wasm-playground .entry-pill")).toContainText(
      "Entry: main()",
    );

    const checkBtn = page.locator(".wasm-playground button", { hasText: "Check" });
    const runBtn = page.locator(".wasm-playground button", { hasText: "Run" });
    const pgOutput = page.locator(".playground-console .output");

    await checkBtn.click();
    await expect(pgOutput).toHaveClass(/ok/);
    await expect(pgOutput).toContainText("Type-check OK");

    await runBtn.click();
    await expect(pgOutput).toHaveClass(/ok/);
    await expect(pgOutput).toContainText("42");

    if (isPhone) {
      await expect(page.locator("#mobile-example-select")).toHaveValue("");
    }

    await assertNotTruncatedNoOverflow(
      page.locator(".wasm-playground .status-indicator .status-text"),
      page,
      "playground ready status copy",
    );

    // Reload and verify #code= deep link persists and still runs
    await page.reload();
    await waitForPlaygroundReady(page);
    await expect(page.locator(".wasm-playground .cm-content")).toContainText(
      "return 6 * 7",
    );
    await runBtn.click();
    await expect(pgOutput).toHaveClass(/ok/);
    await expect(pgOutput).toContainText("42");

    // 2. Example picker synchronization (mobile <select> and desktop sidebar)
    if (isPhone) {
      const mobileSelect = page.locator("#mobile-example-select");
      await mobileSelect.selectOption("factorial");
      await expect(mobileSelect).toHaveValue("factorial");
      await expect(page.locator(".wasm-playground .cm-content")).toContainText(
        "cell factorial",
      );
      await runBtn.click();
      await expect(pgOutput).toHaveClass(/ok/);
      await expect(pgOutput).toContainText("720");

      const patternCard = page
        .locator(".example-block")
        .filter({ hasText: "Pattern Matching" });
      await patternCard.locator(".try-button").click();
      await expect(mobileSelect).toHaveValue("");
      await expect(page.locator(".wasm-playground .cm-content")).toContainText(
        "cell classify",
      );
      await runBtn.click();
      await expect(pgOutput).toHaveClass(/ok/);
      await expect(pgOutput).toContainText("many");

      await mobileSelect.selectOption("hello");
      await expect(mobileSelect).toHaveValue("hello");
      await runBtn.click();
      await expect(pgOutput).toHaveClass(/ok/);
      await expect(pgOutput).toContainText("Hello, World!");
    } else {
      const factorialBtn = page.locator(".playground-sidebar .example-item", {
        hasText: "Factorial",
      });
      await factorialBtn.click();
      await expect(factorialBtn).toHaveAttribute("aria-pressed", "true");
      await runBtn.click();
      await expect(pgOutput).toHaveClass(/ok/);
      await expect(pgOutput).toContainText("720");

      const patternCard = page
        .locator(".example-block")
        .filter({ hasText: "Pattern Matching" });
      await patternCard.locator(".try-button").click();
      await expect(factorialBtn).toHaveAttribute("aria-pressed", "false");
      await runBtn.click();
      await expect(pgOutput).toHaveClass(/ok/);
      await expect(pgOutput).toContainText("many");
    }

    // 3. Real WASM classification for requires_imports, complete-module (fragment), and incomplete-fragment (non_runnable)
    await page.goto("/reference/source-model");
    const importsBlock = lumenBlockContaining(page, "import math: add, multiply");
    await expect(importsBlock).toHaveAttribute(
      "data-lumen-status",
      "requires_imports",
      { timeout: 20_000 },
    );
    await expect(importsBlock.locator(".lumen-toolbar-badge")).toHaveText(
      "Multi-file",
    );
    await expect(
      importsBlock.locator(".lumen-toolbar-btn", { hasText: /^Run/ }),
    ).toHaveCount(0);
    await importsBlock.locator(".lumen-toolbar-btn", { hasText: "Info" }).click();
    await expect(importsBlock.locator(".lumen-inline-output")).toContainText(
      /import|lumen run|module/i,
    );
    await importsBlock
      .locator(".lumen-toolbar-btn", { hasText: "Playground" })
      .click();
    await page.waitForURL(/\/playground/);
    await waitForPlaygroundReady(page);
    await expect(page.locator(".wasm-playground .entry-pill")).toContainText(
      "Multi-file",
    );

    await page.goto("/learn/tour");
    const completeModuleBlock = lumenBlockContaining(
      page,
      "cell greet(name: String) -> String",
    );
    await expect(completeModuleBlock).toHaveAttribute(
      "data-lumen-status",
      "fragment",
      { timeout: 20_000 },
    );
    await completeModuleBlock
      .locator(".lumen-toolbar-btn", { hasText: "Check" })
      .click();
    await expect(completeModuleBlock.locator(".lumen-inline-output")).toHaveClass(
      /success/,
    );
    await expect(
      completeModuleBlock.locator(".lumen-inline-output"),
    ).toContainText("Type-check OK");

    const incompleteBlock = lumenBlockContaining(
      page,
      "let Point(x, y) = my_point",
    );
    await expect(incompleteBlock).toHaveAttribute(
      "data-lumen-status",
      "non_runnable",
      { timeout: 20_000 },
    );
    await incompleteBlock
      .locator(".lumen-toolbar-btn", { hasText: "Check" })
      .click();
    await expect(incompleteBlock.locator(".lumen-inline-output")).toHaveClass(
      /error/,
    );
    await expect(incompleteBlock.locator(".lumen-inline-output")).toContainText(
      "my_point",
    );

    expect(errors).toEqual([]);
  });

  test("recovers inline CodeBlockRunner after a one-shot inspect fault via Retry and runs real WASM output", async ({
    page,
  }) => {
    const errors = attachErrorGuard(page);
    const tracker = await installOneShotInspectFaultRoute(page);

    await page.goto("/examples/hello-world");

    const helloBlock = lumenBlockContaining(page, 'return "Hello, World!"');
    await expect(helloBlock).toHaveAttribute("data-lumen-status", "error", {
      timeout: 20_000,
    });
    expect(tracker.getRouteError()).toBeNull();
    expect(tracker.initialUrls.length).toBeGreaterThanOrEqual(1);

    await expect(helloBlock.locator(".lumen-toolbar-badge")).toHaveText(
      "Runtime error",
    );
    await assertNotTruncatedNoOverflow(
      helloBlock.locator(".lumen-toolbar-note"),
      page,
      "inline inspect retry note",
    );
    await expect(helloBlock.locator(".lumen-inline-output")).toHaveClass(/error/);
    await expect(helloBlock.locator(".lumen-inline-output")).toContainText(
      "WASM runtime error during inspect",
    );
    await expect(helloBlock.locator(".lumen-inline-output")).toContainText(
      "unreachable",
    );
    await expect(
      helloBlock.locator(".lumen-toolbar-btn", { hasText: /^Run/ }),
    ).toHaveCount(0);

    const retryBtn = helloBlock.locator(".lumen-toolbar-btn", {
      hasText: "Retry",
    });
    await expect(retryBtn).toBeVisible();
    await expect(retryBtn).toBeEnabled();

    const reloadsBeforeRetry = tracker.reloadUrls.length;
    await retryBtn.click();

    // Stale error state, stale "Runtime error" badge, and stale info.reason clear and block re-classifies accurately
    await expect(helloBlock).toHaveAttribute("data-lumen-status", "runnable", {
      timeout: 20_000,
    });
    await expect(helloBlock).toHaveAttribute("data-lumen-entry", "main");
    await expect(helloBlock.locator(".lumen-toolbar-badge")).not.toContainText(
      "Runtime error",
    );
    await expect(helloBlock.locator(".lumen-toolbar-badge")).toHaveText(
      /^(Runnable|Entry: main\(\))$/,
    );
    await expect(helloBlock.locator(".lumen-toolbar-note")).toHaveCount(0);
    await expect(helloBlock.locator(".lumen-inline-output")).toHaveCount(0);
    await expect(
      helloBlock.locator(".lumen-toolbar-btn", { hasText: "Retry" }),
    ).toHaveCount(0);
    expect(tracker.reloadUrls.length).toBeGreaterThan(reloadsBeforeRetry);
    expect(tracker.reloadUrls[tracker.reloadUrls.length - 1]).toMatch(
      /\?reload=\d+/,
    );

    // Subsequent real Run executes genuine WASM output
    const runBtn = helloBlock.locator(".lumen-toolbar-btn", { hasText: "Run" });
    await expect(runBtn).toBeVisible();
    await runBtn.click();
    const inlineOutput = helloBlock.locator(".lumen-inline-output");
    await expect(inlineOutput).toHaveClass(/success/);
    await expect(inlineOutput).toContainText("Hello, World!");
    await expect(inlineOutput).not.toContainText("WASM runtime error");

    expect(errors).toEqual([]);
  });
});
