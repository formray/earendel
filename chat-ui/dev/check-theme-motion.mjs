// Test the real component. Verify that individual dots, not just the outer
// box, change position, and that both motion preferences stop the renderer.
export async function checkThemeMotion(page, engine) {
  const orb = page.locator('[data-place="welcome"]');
  const high = page.getByRole("switch", { name: "High contrast" });
  const dialog = page.getByRole("button", { name: /^Settings/ }).first();
  const open = async () => {
    await dialog.click();
    if (!(await page.locator('[data-palette="helix"][role="radio"]').isVisible())) {
      await page.getByText("Appearance", { exact: true }).first().click();
    }
  };
  const select = async (id) => {
    await page.locator('button[data-palette="' + id + '"]').click();
    await page.waitForSelector('html[data-palette="' + id + '"]');
    await page.keyboard.press("Escape");
  };
  const movement = async (want) => {
    await orb.locator("circle").first().waitFor({ state: "attached" });
    await page.waitForTimeout(300);
    const points = () => orb.evaluate((el) => Array.from(el.querySelectorAll("circle"), (p) => p.getAttribute("cx")).join());
    const first = await points();
    const before = await orb.screenshot();
    await page.waitForTimeout(440);
    const changed = first !== await points();
    if (changed !== want || (!before.equals(await orb.screenshot())) !== want) {
      throw new Error(engine + ": incorrect orb motion, expected moving=" + want);
    }
  };
  for (const id of ["helix", "caldera"]) {
    await page.emulateMedia({ reducedMotion: "no-preference" });
    await open();
    // A previous interrupted run can leave high contrast on in the test profile.
    if (await high.getAttribute("aria-checked") === "true") {
      await high.click();
      await page.waitForSelector('html[data-high-contrast="false"]');
    }
    await select(id);
    await movement(true);
    await page.emulateMedia({ reducedMotion: "reduce" });
    await movement(false);
    await page.emulateMedia({ reducedMotion: "no-preference" });
    await movement(true);
    console.log(engine, id, "particle motion and macOS Reduce Motion passed");
  }
  for (const paused of [true, false]) {
    await open();
    await page.getByRole("button", { name: "Motion", exact: true }).click();
    await page.getByRole("switch", { name: "Reduce animations" }).click();
    await page.waitForSelector('html[data-reduce-motion="' + paused + '"]');
    await page.keyboard.press("Escape");
    await movement(!paused);
  }
  await open();
  if (!await page.locator('button[data-palette="helix"]').isVisible()) {
    await page.getByRole("button", { name: "Theme and color", exact: true }).click();
  }
  await high.click();
  await orb.waitFor({ state: "detached" });
  await page.keyboard.press("Escape");
  // The text field and its toolbar share a rounded border. A second outline
  // around just the text used to cross the first row of buttons.
  const input = page.locator("[data-composer-style] textarea");
  await input.click();
  const focus = await input.evaluate((el) => {
    const frame = getComputedStyle(el.parentElement);
    return {
      inner: getComputedStyle(el).outlineStyle,
      outer: frame.outlineStyle,
      width: frame.outlineWidth,
      radius: frame.borderRadius,
    };
  });
  if (focus.inner !== "none" || focus.outer !== "solid" || !(parseFloat(focus.width) > 0) || !parseFloat(focus.radius)) {
    throw new Error(engine + " incorrect high contrast composer focus " + JSON.stringify(focus));
  }
  // WebKit on macOS uses Option-Tab to include buttons in the tab order.
  await page.keyboard.press(engine === "webkit" && process.platform === "darwin" ? "Alt+Tab" : "Tab");
  const buttonFocused = await page.evaluate(() => {
    const el = document.activeElement;
    const frame = el.closest("[data-composer-frame]");
    return frame && getComputedStyle(frame).outlineStyle === "none" && el.matches("button:focus-visible")
      && getComputedStyle(el).outlineStyle === "solid";
  });
  if (!buttonFocused) throw new Error(engine + " missing toolbar keyboard focus");
  await open();
  await high.click();
  await select("earendel");
  await orb.waitFor({ state: "detached" });
}
