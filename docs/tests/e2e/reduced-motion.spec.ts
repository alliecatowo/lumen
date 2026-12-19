import { expect, test, type Page } from "@playwright/test";

function motion(page: Page, selector: string) {
  return page.locator(selector).first().evaluate((el) => {
    const style = getComputedStyle(el);
    return {
      animation: style.animationName,
      transition: style.transitionDuration,
      scroll: getComputedStyle(document.documentElement).scrollBehavior,
    };
  });
}

const still = { animation: "none", transition: "0s", scroll: "auto" };

test.describe("prefers-reduced-motion (#248)", () => {
  test("stops the hero, card and status-pulse motion", async ({ page }) => {
    await page.emulateMedia({ reducedMotion: "reduce" });

    await page.goto("/");
    expect(await motion(page, ".VPHero")).toEqual(still);
    expect(await motion(page, ".VPFeature")).toEqual(still);

    await page.goto("/playground");
    expect(await motion(page, ".wasm-playground .pulse")).toEqual(still);
    expect(await motion(page, ".wasm-playground .btn-primary")).toEqual(still);
  });

  test("leaves motion on without the preference", async ({ page }) => {
    await page.emulateMedia({ reducedMotion: "no-preference" });

    await page.goto("/");
    expect((await motion(page, ".VPHero")).animation).toBe("hero-rise");
    expect((await motion(page, ".VPFeature")).transition).not.toBe("0s");

    await page.goto("/playground");
    expect((await motion(page, ".wasm-playground .pulse")).animation).toContain("pulse");
  });
});
