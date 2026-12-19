import { expect, test, type Page } from "@playwright/test";

const KEYWORD = "rgb(5, 80, 174)";
const STRING = "rgb(17, 99, 41)";

async function openPlayground(page: Page, hash = "") {
  await page.emulateMedia({ colorScheme: "light" });
  await page.goto(`/playground${hash}`);
  await expect(page.locator(".wasm-playground .cm-content .cm-line span").first())
    .toBeVisible({ timeout: 20_000 });
  await page.locator(".wasm-playground .cm-editor").scrollIntoViewIfNeeded();
}

function token(page: Page, line: string | RegExp, text: string | RegExp) {
  return page
    .locator(".wasm-playground .cm-line", { hasText: line })
    .first()
    .locator("span", { hasText: text })
    .first();
}

test.describe("Playground layout and highlighting (#241)", () => {
  test("keeps side gutters around every page section", async ({ page }) => {
    await openPlayground(page);
    const width = await page.evaluate(() => document.documentElement.clientWidth);

    for (const selector of [
      ".VPPage h1",
      ".VPPage h1 + p",
      ".wasm-playground",
      ".VPPage h2 >> nth=0",
      ".example-block >> nth=0",
      ".VPPage h2 >> nth=1",
      ".VPPage div[class*='language-bash']",
    ]) {
      const box = await page.locator(selector).boundingBox();
      expect(box, selector).not.toBeNull();
      // VitePress bleeds code blocks to the screen edge on phones by design.
      if (selector.includes("language-bash") && width < 640) continue;
      expect(box!.x, `${selector} left gutter`).toBeGreaterThanOrEqual(16);
      expect(box!.x + box!.width, `${selector} right gutter`)
        .toBeLessThanOrEqual(width - 16);
    }
    expect(await page.evaluate(() => document.documentElement.scrollWidth))
      .toBeLessThanOrEqual(width);
  });

  test("highlights the Error Handling example past its interpolations", async ({
    page,
  }) => {
    await openPlayground(page);
    const mobileSelect = page.locator("#mobile-example-select");
    if (await mobileSelect.isVisible()) {
      await mobileSelect.selectOption("error");
    } else {
      await page.locator(".example-item", { hasText: "Error Handling" }).click();
    }
    await page.locator(".wasm-playground .cm-editor").scrollIntoViewIfNeeded();

    await expect(token(page, "ok(v)", /= \{/)).toHaveCSS("color", STRING);
    await expect(token(page, "return join", "return")).toHaveCSS("color", KEYWORD);
    await expect(token(page, /^end$/, "end")).toHaveCSS("color", KEYWORD);
    await expect(
      page.locator(".wasm-playground .cm-line").last().locator("span"),
    ).toHaveCSS("color", KEYWORD);
  });

  test("closes interpolations that contain nested braces and strings", async ({
    page,
  }) => {
    const source = [
      "cell main() -> String",
      '  let a = "x {join({"k": "}"}, ", ")} tail"',
      "  return a",
      "end",
    ].join("\n");
    await openPlayground(
      page,
      `#code=${Buffer.from(source, "utf8").toString("base64url")}`,
    );

    await expect(token(page, "let a", "tail")).toHaveCSS("color", STRING);
    await expect(token(page, "return a", "return")).toHaveCSS("color", KEYWORD);
  });
});
