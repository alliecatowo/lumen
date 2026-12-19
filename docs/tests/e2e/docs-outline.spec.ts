import { expect, test } from "@playwright/test";

// VitePress's outline scroll-spy throttles with a trailing setTimeout that it
// does not cancel on unmount (see the patch in .vitepress/config.ts).
test("leaving a doc page with a pending outline scroll update raises no page error", async ({
  page,
}) => {
  const pageErrors: Error[] = [];
  page.on("pageerror", (err) => pageErrors.push(err));

  // A controlled clock keeps the trailing timer pending until after unmount.
  await page.clock.install();
  await page.goto("/examples/hello-world");
  await expect(page.locator(".VPDocAsideOutline")).toHaveCount(1);
  await page.clock.runFor(500);
  await page.clock.pauseAt(Date.now() + 60_000);

  await page.evaluate(() => {
    // The first event runs at once; the second schedules the trailing call.
    window.dispatchEvent(new Event("scroll"));
    window.dispatchEvent(new Event("scroll"));
    document.querySelector<HTMLAnchorElement>('a[href$="/playground"]')!.click();
  });
  await expect(page.locator(".wasm-playground")).toHaveCount(1);
  await expect(page.locator(".VPDocAsideOutline")).toHaveCount(0);
  await page.clock.runFor(500);

  expect(pageErrors).toEqual([]);
});
