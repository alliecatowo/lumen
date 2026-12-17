import { expect, test, type Page } from "@playwright/test";

const APPEARANCE_KEY = "vitepress-theme-appearance";

const ALL_TOKENS_SNIPPET = [
  "# comment token",
  "cell demo(flag: Bool) -> Int",
  '  let msg = "hello"',
  "  if flag == true",
  "    return len(msg) + 42",
  "  end",
  "  return 0",
  "end",
].join("\n");

const INVALID_TYPE_SNIPPET = [
  "cell main() -> Int",
  '  return "not an int"',
  "end",
].join("\n");

type ContrastEntry = {
  text: string;
  color: string;
  effectiveBg: string;
  ratio: number;
};

type PlaygroundContrastSnapshot = {
  isDarkClass: boolean;
  bodyBg: string;
  bodyColor: string;
  bodyContrast: number;
  playgroundMainBg: string;
  editorBg: string;
  contentColor: string;
  contentContrast: number;
  guttersBg: string;
  guttersColor: string;
  guttersContrast: number;
  gutterElements: ContrastEntry[];
  tokens: ContrastEntry[];
};

function attachErrorGuard(page: Page): Error[] {
  const errors: Error[] = [];
  page.on("pageerror", (err) => errors.push(err));
  return errors;
}

function encodePlaygroundHash(code: string): string {
  return `#code=${Buffer.from(code, "utf8").toString("base64url")}`;
}

async function waitForEditorMounted(page: Page) {
  await expect(page.locator(".wasm-playground .cm-editor")).toBeVisible({
    timeout: 20_000,
  });
  await expect(
    page.locator(".wasm-playground .cm-content .cm-line span").first(),
  ).toBeVisible({ timeout: 20_000 });
}

async function waitForPlaygroundReady(page: Page) {
  await waitForEditorMounted(page);
  await expect(page.locator(".wasm-playground .status-indicator")).toContainText(
    "Ready (lumen-wasm v",
    { timeout: 20_000 },
  );
}

async function selectExample(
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
}

async function toggleAppearance(page: Page) {
  const navBarSwitch = page.locator(".VPNavBarAppearance .VPSwitchAppearance");
  if (await navBarSwitch.isVisible()) {
    await navBarSwitch.click();
    return;
  }

  const navBarExtra = page.locator(".VPNavBarExtra");
  if (await navBarExtra.isVisible()) {
    await navBarExtra.locator("button.button").click();
    const extraSwitch = navBarExtra.locator(".VPSwitchAppearance");
    await expect(extraSwitch).toBeVisible();
    await extraSwitch.click();
    return;
  }

  const hamburger = page.locator(".VPNavBarHamburger");
  await expect(hamburger).toBeVisible();
  await hamburger.click();

  const screenSwitch = page.locator(".VPNavScreenAppearance .VPSwitchAppearance");
  await expect(screenSwitch).toBeVisible();
  await screenSwitch.click();

  // Close mobile navigation drawer so the playground remains interactive.
  await hamburger.click();
  await expect(screenSwitch).toBeHidden();
}

async function measurePlaygroundContrast(
  page: Page,
): Promise<PlaygroundContrastSnapshot> {
  await expect(page.locator(".wasm-playground .cm-content")).toHaveCSS(
    "font-family",
    /JetBrains Mono/,
  );
  return page.evaluate(() => {
    type Rgb = [number, number, number];
    type Rgba = [number, number, number, number];

    function parseRgba(input: string): Rgba {
      const normalized = input.trim().toLowerCase();
      if (!normalized || normalized === "transparent") {
        return [0, 0, 0, 0];
      }
      const match = normalized.match(
        /^rgba?\(\s*([\d.]+)[\s,]+([\d.]+)[\s,]+([\d.]+)(?:\s*[,/]\s*([\d.]+%?))?\s*\)$/,
      );
      if (!match) {
        throw new Error(`Unsupported CSS color value: ${input}`);
      }
      const r = Number(match[1]);
      const g = Number(match[2]);
      const b = Number(match[3]);
      let a = 1;
      if (match[4] !== undefined) {
        a = match[4].endsWith("%")
          ? Number(match[4].slice(0, -1)) / 100
          : Number(match[4]);
      }
      return [r, g, b, a];
    }

    function compositeOver(fg: Rgba, bg: Rgb): Rgb {
      const a = Math.max(0, Math.min(1, fg[3]));
      return [
        fg[0] * a + bg[0] * (1 - a),
        fg[1] * a + bg[1] * (1 - a),
        fg[2] * a + bg[2] * (1 - a),
      ];
    }

    function getEffectiveBackground(el: Element): Rgb {
      const layers: Rgba[] = [];
      let base: Rgb = [255, 255, 255];
      let cur: Element | null = el;
      while (cur) {
        const bg = parseRgba(window.getComputedStyle(cur).backgroundColor);
        if (bg[3] >= 0.999) {
          base = [bg[0], bg[1], bg[2]];
          break;
        }
        if (bg[3] > 0) {
          layers.push(bg);
        }
        cur = cur.parentElement;
      }
      let resolved = base;
      for (let i = layers.length - 1; i >= 0; i--) {
        resolved = compositeOver(layers[i], resolved);
      }
      return resolved;
    }

    function relativeLuminance([r, g, b]: Rgb): number {
      const toLinear = (channel: number) => {
        const s = channel / 255;
        return s <= 0.04045 ? s / 12.92 : Math.pow((s + 0.055) / 1.055, 2.4);
      };
      return (
        0.2126 * toLinear(r) + 0.7152 * toLinear(g) + 0.0722 * toLinear(b)
      );
    }

    function contrastRatio(fg: Rgb, bg: Rgb): number {
      const l1 = relativeLuminance(fg);
      const l2 = relativeLuminance(bg);
      return (Math.max(l1, l2) + 0.05) / (Math.min(l1, l2) + 0.05);
    }

    function formatRgb([r, g, b]: Rgb): string {
      return `rgb(${Math.round(r)}, ${Math.round(g)}, ${Math.round(b)})`;
    }

    function isVisibleElement(el: Element): boolean {
      const style = window.getComputedStyle(el);
      if (style.display === "none" || style.visibility === "hidden") {
        return false;
      }
      const rect = el.getBoundingClientRect();
      return rect.width > 0 && rect.height > 0;
    }

    const cmEditor = document.querySelector(".wasm-playground .cm-editor");
    const cmContent = document.querySelector(".wasm-playground .cm-content");
    const cmGutters = document.querySelector(".wasm-playground .cm-gutters");
    const playgroundMain = document.querySelector(
      ".wasm-playground .playground-main",
    );

    if (!cmEditor || !cmContent || !cmGutters || !playgroundMain) {
      throw new Error("Expected mounted CodeMirror playground elements.");
    }

    const bodyStyle = window.getComputedStyle(document.body);
    const bodyBgRgb = getEffectiveBackground(document.body);
    const bodyFgRgb = compositeOver(parseRgba(bodyStyle.color), bodyBgRgb);

    const contentStyle = window.getComputedStyle(cmContent);
    const contentBgRgb = getEffectiveBackground(cmContent);
    const contentFgRgb = compositeOver(
      parseRgba(contentStyle.color),
      contentBgRgb,
    );

    const guttersStyle = window.getComputedStyle(cmGutters);
    const guttersBgRgb = getEffectiveBackground(cmGutters);
    const guttersFgRgb = compositeOver(
      parseRgba(guttersStyle.color),
      guttersBgRgb,
    );

    const gutterElements: ContrastEntry[] = [];
    for (const el of Array.from(
      cmGutters.querySelectorAll(".cm-gutterElement"),
    )) {
      const text = (el.textContent ?? "").trim();
      if (!text || !isVisibleElement(el)) continue;
      const style = window.getComputedStyle(el);
      const bgRgb = getEffectiveBackground(el);
      const fgRgb = compositeOver(parseRgba(style.color), bgRgb);
      gutterElements.push({
        text,
        color: formatRgb(fgRgb),
        effectiveBg: formatRgb(bgRgb),
        ratio: contrastRatio(fgRgb, bgRgb),
      });
    }

    const tokens: ContrastEntry[] = [];
    for (const span of Array.from(cmContent.querySelectorAll(".cm-line span"))) {
      const hasDirectText = Array.from(span.childNodes).some(
        (node) =>
          node.nodeType === Node.TEXT_NODE &&
          (node.textContent ?? "").trim().length > 0,
      );
      if (!hasDirectText || !isVisibleElement(span)) continue;
      const text = (span.textContent ?? "").trim();
      const style = window.getComputedStyle(span);
      const bgRgb = getEffectiveBackground(span);
      const fgRgb = compositeOver(parseRgba(style.color), bgRgb);
      tokens.push({
        text,
        color: formatRgb(fgRgb),
        effectiveBg: formatRgb(bgRgb),
        ratio: contrastRatio(fgRgb, bgRgb),
      });
    }

    return {
      isDarkClass: document.documentElement.classList.contains("dark"),
      bodyBg: bodyStyle.backgroundColor,
      bodyColor: formatRgb(bodyFgRgb),
      bodyContrast: contrastRatio(bodyFgRgb, bodyBgRgb),
      playgroundMainBg: window.getComputedStyle(playgroundMain).backgroundColor,
      editorBg: window.getComputedStyle(cmEditor).backgroundColor,
      contentColor: formatRgb(contentFgRgb),
      contentContrast: contrastRatio(contentFgRgb, contentBgRgb),
      guttersBg: guttersStyle.backgroundColor,
      guttersColor: formatRgb(guttersFgRgb),
      guttersContrast: contrastRatio(guttersFgRgb, guttersBgRgb),
      gutterElements,
      tokens,
    };
  });
}

function assertContrastSnapshot(
  snapshot: PlaygroundContrastSnapshot,
  mode: "light" | "dark",
  label: string,
) {
  const expectedDark = mode === "dark";
  const expectedBg = expectedDark ? "rgb(13, 13, 13)" : "rgb(255, 255, 255)";
  const expectedGutterBg = expectedDark
    ? "rgb(26, 26, 26)"
    : "rgb(246, 248, 250)";

  expect(snapshot.isDarkClass, `${label}: html.dark state`).toBe(expectedDark);
  expect(snapshot.editorBg, `${label}: .cm-editor background`).toBe(expectedBg);
  expect(snapshot.bodyBg, `${label}: body background`).toBe(expectedBg);
  expect(snapshot.playgroundMainBg, `${label}: .playground-main background`).toBe(
    expectedBg,
  );
  expect(snapshot.guttersBg, `${label}: .cm-gutters background`).toBe(
    expectedGutterBg,
  );

  expect(
    snapshot.bodyContrast,
    `${label}: body contrast (${snapshot.bodyColor} on ${snapshot.bodyBg})`,
  ).toBeGreaterThanOrEqual(4.5);
  expect(
    snapshot.contentContrast,
    `${label}: .cm-content contrast (${snapshot.contentColor} on ${snapshot.editorBg})`,
  ).toBeGreaterThanOrEqual(4.5);
  expect(
    snapshot.guttersContrast,
    `${label}: .cm-gutters contrast (${snapshot.guttersColor} on ${snapshot.guttersBg})`,
  ).toBeGreaterThanOrEqual(4.5);

  expect(
    snapshot.gutterElements.length,
    `${label}: expected visible gutter elements`,
  ).toBeGreaterThan(0);
  const failingGutters = snapshot.gutterElements.filter((g) => g.ratio < 4.5);
  expect(
    failingGutters,
    `${label}: gutter elements below 4.5:1 WCAG AA`,
  ).toEqual([]);

  expect(
    snapshot.tokens.length,
    `${label}: expected visible syntax tokens`,
  ).toBeGreaterThan(0);
  const failingTokens = snapshot.tokens.filter((t) => t.ratio < 4.5);
  expect(
    failingTokens,
    `${label}: syntax tokens below 4.5:1 WCAG AA`,
  ).toEqual([]);
}

test.describe("Playground light/dark first-paint contrast and theme sync (#228)", () => {
  test("renders readable light-mode first paint with WCAG AA contrast across all syntax tokens", async ({
    page,
  }) => {
    const errors = attachErrorGuard(page);

    await page.emulateMedia({ colorScheme: "light" });
    await page.goto("/playground");
    await waitForEditorMounted(page);

    const firstPaint = await measurePlaygroundContrast(page);
    assertContrastSnapshot(firstPaint, "light", "fresh light-mode first paint");

    // Regression guard for #228: identifiers must not render as #e0e0e0 (1.32:1) on #ffffff.
    const mainIdent = firstPaint.tokens.find((t) => t.text === "main");
    expect(mainIdent, "Expected identifier token 'main' on first paint").toBeDefined();
    expect(mainIdent!.color).not.toBe("rgb(224, 224, 224)");
    expect(mainIdent!.color).toBe("rgb(31, 35, 40)");
    expect(mainIdent!.ratio).toBeGreaterThanOrEqual(4.5);
    expect(mainIdent!.ratio).toBeGreaterThan(10);

    // Verify every HighlightStyle tag (comment, keyword, atom, number, string, type, builtin, operator, punctuation, identifier).
    await page.evaluate((hash) => {
      window.location.hash = hash;
    }, encodePlaygroundHash(ALL_TOKENS_SNIPPET));
    await expect(page.locator(".wasm-playground .cm-content")).toContainText(
      "# comment token",
    );

    const allTokens = await measurePlaygroundContrast(page);
    assertContrastSnapshot(allTokens, "light", "light-mode all syntax tags");

    expect(errors).toEqual([]);
  });

  test("renders readable dark-mode first paint with WCAG AA contrast across all syntax tokens", async ({
    page,
  }) => {
    const errors = attachErrorGuard(page);

    await page.emulateMedia({ colorScheme: "dark" });
    await page.goto("/playground");
    await waitForEditorMounted(page);

    const firstPaint = await measurePlaygroundContrast(page);
    assertContrastSnapshot(firstPaint, "dark", "fresh dark-mode first paint");

    const mainIdent = firstPaint.tokens.find((t) => t.text === "main");
    expect(mainIdent, "Expected identifier token 'main' on dark first paint").toBeDefined();
    expect(mainIdent!.color).toBe("rgb(240, 244, 248)");
    expect(mainIdent!.ratio).toBeGreaterThanOrEqual(4.5);

    await page.evaluate((hash) => {
      window.location.hash = hash;
    }, encodePlaygroundHash(ALL_TOKENS_SNIPPET));
    await expect(page.locator(".wasm-playground .cm-content")).toContainText(
      "# comment token",
    );

    const allTokens = await measurePlaygroundContrast(page);
    assertContrastSnapshot(allTokens, "dark", "dark-mode all syntax tags");

    expect(errors).toEqual([]);
  });

  test("honors saved light preference under dark OS without contrast inversion and persists across reload", async ({
    page,
  }) => {
    const errors = attachErrorGuard(page);

    await page.emulateMedia({ colorScheme: "dark" });
    await page.addInitScript((key) => {
      if (!window.localStorage.getItem(key)) {
        window.localStorage.setItem(key, "light");
      }
    }, APPEARANCE_KEY);

    await page.goto("/playground");
    await waitForEditorMounted(page);

    await expect(page.locator("html")).not.toHaveClass(/\bdark\b/);
    await expect(page.locator(".wasm-playground .cm-editor")).toHaveCSS(
      "background-color",
      "rgb(255, 255, 255)",
    );
    await expect(page.locator("body")).toHaveCSS(
      "background-color",
      "rgb(255, 255, 255)",
    );

    const initial = await measurePlaygroundContrast(page);
    assertContrastSnapshot(initial, "light", "saved light under dark OS");

    await page.reload();
    await waitForEditorMounted(page);

    await expect(page.locator("html")).not.toHaveClass(/\bdark\b/);
    await expect(page.locator(".wasm-playground .cm-editor")).toHaveCSS(
      "background-color",
      "rgb(255, 255, 255)",
    );
    await expect(page.locator("body")).toHaveCSS(
      "background-color",
      "rgb(255, 255, 255)",
    );

    const reloaded = await measurePlaygroundContrast(page);
    assertContrastSnapshot(
      reloaded,
      "light",
      "saved light under dark OS after reload",
    );

    const saved = await page.evaluate(
      (key) => window.localStorage.getItem(key),
      APPEARANCE_KEY,
    );
    expect(saved).toBe("light");
    expect(errors).toEqual([]);
  });

  test("synchronizes CM6 editor and page backgrounds on VitePress appearance toggle and reload", async ({
    page,
  }) => {
    const errors = attachErrorGuard(page);

    await page.emulateMedia({ colorScheme: "light" });
    await page.goto("/playground");
    await waitForEditorMounted(page);

    assertContrastSnapshot(
      await measurePlaygroundContrast(page),
      "light",
      "initial light before toggle",
    );

    // Toggle light -> dark via VitePress appearance switcher
    await toggleAppearance(page);
    await expect(page.locator("html")).toHaveClass(/\bdark\b/);
    await expect(page.locator(".wasm-playground .cm-editor")).toHaveCSS(
      "background-color",
      "rgb(13, 13, 13)",
    );
    await expect(page.locator("body")).toHaveCSS(
      "background-color",
      "rgb(13, 13, 13)",
    );
    expect(
      await page.evaluate(
        (key) => window.localStorage.getItem(key),
        APPEARANCE_KEY,
      ),
    ).toBe("dark");
    assertContrastSnapshot(
      await measurePlaygroundContrast(page),
      "dark",
      "toggled dark mode",
    );

    // Reload and confirm dark preference persists for both page and CM6
    await page.reload();
    await waitForEditorMounted(page);
    await expect(page.locator("html")).toHaveClass(/\bdark\b/);
    await expect(page.locator(".wasm-playground .cm-editor")).toHaveCSS(
      "background-color",
      "rgb(13, 13, 13)",
    );
    await expect(page.locator("body")).toHaveCSS(
      "background-color",
      "rgb(13, 13, 13)",
    );
    assertContrastSnapshot(
      await measurePlaygroundContrast(page),
      "dark",
      "persisted dark mode after reload",
    );

    // Toggle dark -> light and confirm live update + reload persistence
    await toggleAppearance(page);
    await expect(page.locator("html")).not.toHaveClass(/\bdark\b/);
    await expect(page.locator(".wasm-playground .cm-editor")).toHaveCSS(
      "background-color",
      "rgb(255, 255, 255)",
    );
    await expect(page.locator("body")).toHaveCSS(
      "background-color",
      "rgb(255, 255, 255)",
    );
    assertContrastSnapshot(
      await measurePlaygroundContrast(page),
      "light",
      "toggled back to light mode",
    );

    await page.reload();
    await waitForEditorMounted(page);
    await expect(page.locator("html")).not.toHaveClass(/\bdark\b/);
    await expect(page.locator(".wasm-playground .cm-editor")).toHaveCSS(
      "background-color",
      "rgb(255, 255, 255)",
    );
    assertContrastSnapshot(
      await measurePlaygroundContrast(page),
      "light",
      "persisted light mode after reload",
    );

    expect(errors).toEqual([]);
  });

  test("preserves Check/Run, invalid-source recovery without reload, and keyboard Tab/Esc+Tab navigation", async ({
    page,
  }) => {
    const errors = attachErrorGuard(page);

    await page.emulateMedia({ colorScheme: "light" });
    await page.goto("/playground");
    await waitForPlaygroundReady(page);

    const checkBtn = page.locator(".wasm-playground button", {
      hasText: "Check",
    });
    const runBtn = page.locator(".wasm-playground button", { hasText: "Run" });
    const pgOutput = page.locator(".playground-console .output");

    // 1. Hello World Check + Run
    await checkBtn.click();
    await expect(pgOutput).toHaveClass(/ok/);
    await expect(pgOutput).toContainText("Type-check OK");

    await runBtn.click();
    await expect(pgOutput).toHaveClass(/ok/);
    await expect(pgOutput).toContainText("Hello, World!");

    // 2. Records Check + Run => 5.0
    await selectExample(page, "records", "Records");
    await expect(page.locator(".wasm-playground .cm-content")).toContainText(
      "record Point",
    );

    await checkBtn.click();
    await expect(pgOutput).toHaveClass(/ok/);
    await expect(pgOutput).toContainText("Type-check OK");

    await runBtn.click();
    await expect(pgOutput).toHaveClass(/ok/);
    await expect(pgOutput).toContainText("5.0");

    // 3. Invalid-source diagnostic + valid-preset recovery without page reload
    await page.evaluate((hash) => {
      window.location.hash = hash;
    }, encodePlaygroundHash(INVALID_TYPE_SNIPPET));
    await expect(page.locator(".wasm-playground .cm-content")).toContainText(
      'return "not an int"',
    );

    await checkBtn.click();
    await expect(pgOutput).toHaveClass(/error/);
    await expect(pgOutput).not.toBeEmpty();
    await expect(checkBtn).toBeEnabled();
    await expect(runBtn).toBeEnabled();

    await runBtn.click();
    await expect(pgOutput).toHaveClass(/error/);
    await expect(checkBtn).toBeEnabled();
    await expect(runBtn).toBeEnabled();

    await selectExample(page, "hello", "Hello World");
    await expect(page.locator(".wasm-playground .cm-content")).toContainText(
      'return "Hello, World!"',
    );

    await checkBtn.click();
    await expect(pgOutput).toHaveClass(/ok/);
    await expect(pgOutput).toContainText("Type-check OK");

    await runBtn.click();
    await expect(pgOutput).toHaveClass(/ok/);
    await expect(pgOutput).toContainText("Hello, World!");

    // 4. Keyboard navigation: Tab indents inside editor, Esc -> Tab moves focus out
    const cmEditor = page.locator(".wasm-playground .cm-editor");
    const firstLine = page
      .locator(".wasm-playground .cm-content .cm-line")
      .first();
    await firstLine.click();
    await expect(cmEditor).toHaveClass(/cm-focused/);
    await expect(cmEditor).toHaveCSS("outline-style", "solid");
    await expect(cmEditor).toHaveCSS("outline-width", "2px");

    const lineBeforeTab = (await firstLine.textContent()) ?? "";
    await page.keyboard.press("Tab");

    const insideAfterTab = await page.evaluate(() => {
      const editor = document.querySelector(".wasm-playground .cm-editor");
      return Boolean(editor && editor.contains(document.activeElement));
    });
    expect(insideAfterTab).toBe(true);
    await expect(cmEditor).toHaveClass(/cm-focused/);
    await expect
      .poll(async () => (await firstLine.textContent()) ?? "")
      .toBe(`  ${lineBeforeTab}`);

    await page.keyboard.press("Escape");
    await page.keyboard.press("Tab");

    await expect(cmEditor).not.toHaveClass(/cm-focused/);
    const insideAfterEscTab = await page.evaluate(() => {
      const editor = document.querySelector(".wasm-playground .cm-editor");
      return Boolean(editor && editor.contains(document.activeElement));
    });
    expect(insideAfterEscTab).toBe(false);

    expect(errors).toEqual([]);
  });
});
