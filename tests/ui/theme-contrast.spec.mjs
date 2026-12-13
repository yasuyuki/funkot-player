import { test, expect } from "@playwright/test";
import AxeBuilder from "@axe-core/playwright";

const themeKey = "funkot-player:theme-preference";

async function chooseTheme(page, value) {
  const trigger = page.getByRole("button", { name: "menu" });
  await trigger.click();
  await page.getByLabel("Theme").selectOption(value);
  return trigger;
}

test("short library pages paint the full viewport without padding overflow", async ({ page }) => {
  await page.goto("/tests/ui/");
  await page.getByRole("button", { name: "menu", exact: true }).waitFor({ state: "visible" });
  await page.evaluate(async () => {
    const { store } = await import("/src/lib/state.svelte.ts");
    store.library = new Map();
    window.__uiFixture.setReply("refresh_library", { rows: [], persistence_error: null });
  });
  await expect(page.locator("section.library li.row")).toHaveCount(0);
  for (const preference of ["light", "dark"]) {
    await chooseTheme(page, preference);
    await page.keyboard.press("Escape");
    const geometry = await page.evaluate(() => ({
      bodyHeight: document.body.getBoundingClientRect().height,
      viewportHeight: innerHeight,
      scrollHeight: document.documentElement.scrollHeight,
    }));
    expect(geometry.bodyHeight, `${preference} body covers the viewport`).toBeGreaterThanOrEqual(geometry.viewportHeight);
    expect(geometry.scrollHeight, `${preference} padding does not add scrolling`).toBe(geometry.viewportHeight);
  }
});

function assertContrast(value, label, minimum) {
  expect(value.ratio, `${label} ${JSON.stringify(value)}`).toBeGreaterThanOrEqual(minimum);
}

test("selected queue titles remain readable while hovered", async ({ page }, testInfo) => {
  await page.goto("/tests/ui/");
  await page.getByRole("button", { name: "menu", exact: true }).waitFor({ state: "visible" });
  if (testInfo.project.name === "narrow") await page.getByRole("tab", { name: "Up next", exact: true }).click();
  const selected = page.locator("section.queue .row-select").first();
  await selected.click();
  for (const preference of ["light", "dark"]) {
    await chooseTheme(page, preference);
    await page.keyboard.press("Escape");
    await selected.hover();
    const contrast = await new AxeBuilder({ page }).include("section.queue .row.selected").withRules(["color-contrast"]).analyze();
    expect(contrast.violations, `${preference} selected queue text`).toEqual([]);
    expect(contrast.incomplete, `${preference} selected queue text incomplete`).toEqual([]);
    const titleContrast = await new AxeBuilder({ page }).include("section.queue .row.selected .title").withRules(["color-contrast-enhanced"]).analyze();
    expect(titleContrast.violations, `${preference} selected queue title 7:1`).toEqual([]);
    expect(titleContrast.incomplete, `${preference} selected queue title incomplete`).toEqual([]);
  }
});

async function measureNormalThemeSurfaces(page) {
  return page.evaluate(() => {
    const color = (value) => {
      const canvas = document.createElement("canvas");
      canvas.width = canvas.height = 1;
      const context = canvas.getContext("2d");
      context.fillStyle = value;
      context.fillRect(0, 0, 1, 1);
      const rgba = Array.from(context.getImageData(0, 0, 1, 1).data);
      if (rgba[3] !== 255) throw new Error(`Expected opaque color: ${value}`);
      return rgba.slice(0, 3);
    };
    const luminance = (value) => {
      const linear = color(value).map((channel) => {
        const normalized = channel / 255;
        return normalized <= 0.04045 ? normalized / 12.92 : ((normalized + 0.055) / 1.055) ** 2.4;
      });
      return 0.2126 * linear[0] + 0.7152 * linear[1] + 0.0722 * linear[2];
    };
    const contrast = (foreground, background) => {
      const [lighter, darker] = [luminance(foreground), luminance(background)].sort((a, b) => b - a);
      return { foreground, background, ratio: (lighter + 0.05) / (darker + 0.05) };
    };
    const style = (selector) => getComputedStyle(document.querySelector(selector));
    const body = style("body");
    const menu = style(".overflow > .menu");
    const input = style("input.search");
    const selected = style("section.queue .row.selected");
    const root = getComputedStyle(document.documentElement);
    return {
      root: {
        theme: document.documentElement.dataset.theme,
        dark: document.documentElement.classList.contains("dark"),
        colorScheme: root.colorScheme,
        forced: matchMedia("(forced-colors: active)").matches,
        forcedColorAdjust: root.forcedColorAdjust,
        gray1: root.getPropertyValue("--gray-1").trim(),
        gray12: root.getPropertyValue("--gray-12").trim(),
      },
      body: contrast(body.color, body.backgroundColor),
      title: contrast(style("section.library .title-text").color, body.backgroundColor),
      heading: contrast(style("section.library .heading").color, body.backgroundColor),
      menu: contrast(style(".overflow > .menu .theme-control").color, menu.backgroundColor),
      input: {
        text: contrast(input.color, input.backgroundColor),
        border: contrast(input.borderColor, body.backgroundColor),
      },
      selection: contrast(selected.outlineColor, body.backgroundColor),
      status: contrast(style("section.queue .badge").color, body.backgroundColor),
    };
  });
}

async function measureNormalThemeDialog(page) {
  return page.locator("section.queue dialog").evaluate((element) => {
    const color = (value) => {
      const canvas = document.createElement("canvas");
      canvas.width = canvas.height = 1;
      const context = canvas.getContext("2d");
      context.fillStyle = value;
      context.fillRect(0, 0, 1, 1);
      const rgba = Array.from(context.getImageData(0, 0, 1, 1).data);
      if (rgba[3] !== 255) throw new Error(`Expected opaque color: ${value}`);
      return rgba.slice(0, 3);
    };
    const luminance = (value) => {
      const linear = color(value).map((channel) => {
        const normalized = channel / 255;
        return normalized <= 0.04045 ? normalized / 12.92 : ((normalized + 0.055) / 1.055) ** 2.4;
      });
      return 0.2126 * linear[0] + 0.7152 * linear[1] + 0.0722 * linear[2];
    };
    const contrast = (foreground, background) => {
      const [lighter, darker] = [luminance(foreground), luminance(background)].sort((a, b) => b - a);
      return { foreground, background, ratio: (lighter + 0.05) / (darker + 0.05) };
    };
    const dialog = getComputedStyle(element);
    const heading = getComputedStyle(element.querySelector("h3"));
    const label = getComputedStyle(element.querySelector("label"));
    const input = getComputedStyle(element.querySelector("input"));
    return {
      heading: contrast(heading.color, dialog.backgroundColor),
      label: contrast(label.color, dialog.backgroundColor),
      input: {
        text: contrast(input.color, input.backgroundColor),
        border: contrast(input.borderColor, dialog.backgroundColor),
      },
    };
  });
}

async function captureBodyCanvas(page) {
  const viewport = page.viewportSize();
  await page.evaluate(() => new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve))));
  return page.screenshot({
    clip: { x: 4, y: viewport.height - 12, width: 8, height: 8 },
    animations: "disabled",
  });
}

async function setSystemLightTheme(page) {
  await page.emulateMedia({ forcedColors: "none", contrast: "no-preference", colorScheme: "light" });
  await chooseTheme(page, "system");
  await expect(page.locator("html")).toHaveAttribute("data-theme", "light");
  await page.keyboard.press("Escape");
  await expect(page.locator(".overflow > .menu")).toHaveCount(0);
}

async function normalAndReleasedBodyCanvases(page) {
  await page.goto("/tests/ui/");
  await setSystemLightTheme(page);
  const baseline = await captureBodyCanvas(page);
  const repeat = await captureBodyCanvas(page);

  await page.emulateMedia({ forcedColors: "active", contrast: "more" });
  await expect.poll(() => page.evaluate(() => matchMedia("(forced-colors: active)").matches)).toBe(true);
  await page.reload();
  await page.emulateMedia({ forcedColors: "none", contrast: "no-preference", colorScheme: "light" });
  await expect.poll(() => page.evaluate(() => matchMedia("(forced-colors: active)").matches)).toBe(false);
  await expect(page.locator("html")).toHaveAttribute("data-theme", "light");
  const released = await captureBodyCanvas(page);
  return { baseline, repeat, released };
}

test("theme choice persists, system follows the OS, and manual choice wins", async ({ page }) => {
  await page.goto("/tests/ui/");
  await expect(page.locator("html")).toHaveAttribute("data-theme", "dark");
  expect(await page.locator("html").evaluate((element) => getComputedStyle(element).colorScheme)).toBe("dark");
  const trigger = await chooseTheme(page, "light");
  await expect(page.locator("html")).toHaveAttribute("data-theme", "light");
  expect(await page.evaluate((key) => localStorage.getItem(key), themeKey)).toBe("light");
  expect(await page.locator("html").evaluate((element) => getComputedStyle(element).colorScheme)).toBe("light");
  await page.keyboard.press("Escape");
  await expect(trigger).toBeFocused();
  await page.reload();
  await expect(page.locator("html")).toHaveAttribute("data-theme", "light");

  await chooseTheme(page, "system");
  await page.emulateMedia({ colorScheme: "light" });
  await expect(page.locator("html")).toHaveAttribute("data-theme", "light");
  await page.emulateMedia({ colorScheme: "dark" });
  await expect(page.locator("html")).toHaveAttribute("data-theme", "dark");
  await page.getByRole("button", { name: "menu" }).click();
  await chooseTheme(page, "light");
  await page.emulateMedia({ colorScheme: "dark" });
  await expect(page.locator("html")).toHaveAttribute("data-theme", "light");
  await page.evaluate((key) => localStorage.setItem(key, "unexpected"), themeKey);
  await page.reload();
  await expect(page.locator("html")).toHaveAttribute("data-theme", "dark");

  await expect.poll(() => page.evaluate(async () => (await import("/src/lib/state.svelte.ts")).store.localeReady)).toBe(true);
  await page.evaluate(async () => (await import("/src/lib/i18n.svelte.ts")).i18n.setLocale("ja"));
  await expect(page.getByRole("tab", { name: "編集モードへ" })).toBeVisible();
  await page.getByRole("button", { name: "menu" }).click();
  await expect(page.getByLabel("テーマ")).toBeVisible();
  await expect(page.getByRole("option", { name: "システム" })).toHaveCount(1);
  await page.keyboard.press("Escape");
  await page.evaluate(async () => (await import("/src/lib/i18n.svelte.ts")).i18n.setLocale("id"));
  await expect(page.getByRole("tab", { name: "Ke mode penyuntingan" })).toBeVisible();
  await page.getByRole("button", { name: "menu" }).click();
  await expect(page.getByLabel("Tema")).toBeVisible();
  await expect(page.getByRole("option", { name: "Sistem" })).toHaveCount(1);
});

test("visible library, queue, and theme menu have no axe contrast violations", async ({ page }, testInfo) => {
  await page.goto("/tests/ui/");
  for (const preference of ["dark", "light"]) {
    await chooseTheme(page, preference);
    const menu = await new AxeBuilder({ page }).include(".overflow > .menu").withRules(["color-contrast"]).analyze();
    expect(menu.violations, `${preference} theme menu`).toEqual([]);
    expect(menu.incomplete, `${preference} theme menu incomplete`).toEqual([]);
    const path = testInfo.outputPath(`${testInfo.project.name}-${preference}-theme-menu.jpg`);
    await page.screenshot({ path, quality: 80, animations: "disabled" });
    await testInfo.attach(`${preference}-theme-menu`, { path, contentType: "image/jpeg" });
    await page.getByRole("button", { name: "menu" }).click();
    const library = await new AxeBuilder({ page }).include("section.library").withRules(["color-contrast"]).analyze();
    expect(library.violations, `${preference} library`).toEqual([]);
    expect(library.incomplete, `${preference} library incomplete`).toEqual([]);
    if (testInfo.project.name === "narrow") await page.getByRole("tab", { name: "Up next" }).click();
    const queue = await new AxeBuilder({ page }).include("section.queue").withRules(["color-contrast"]).analyze();
    expect(queue.violations, `${preference} queue`).toEqual([]);
    const queueIncomplete = queue.incomplete.filter((item) => item.id === "color-contrast");
    expect(queueIncomplete, `${preference} queue incomplete`).toHaveLength(1);
    expect(queueIncomplete[0].nodes.map((node) => node.target)).toEqual([[".menu"]]);
    expect(queueIncomplete[0].nodes[0].any[0].data.messageKey).toBe("nonBmp");
    const iconContrast = await page.locator("section.queue button.menu").evaluate((element) => {
      const color = getComputedStyle(element).color;
      const background = getComputedStyle(element).backgroundColor;
      const bodyBackground = getComputedStyle(document.body).backgroundColor;
      const luminance = (value) => {
        const linear = value.match(/[\d.]+/g).slice(0, 3).map(Number).map((v) => {
          const channel = v / 255;
          return channel <= 0.04045 ? channel / 12.92 : ((channel + 0.055) / 1.055) ** 2.4;
        });
        return 0.2126 * linear[0] + 0.7152 * linear[1] + 0.0722 * linear[2];
      };
      const [a, b] = [luminance(color), luminance(background === "rgba(0, 0, 0, 0)" ? bodyBackground : background)].sort((x, y) => y - x);
      return { color, background, bodyBackground, ratio: (a + 0.05) / (b + 0.05) };
    });
    expect(iconContrast.ratio, `${preference} queue menu icon ${JSON.stringify(iconContrast)}`).toBeGreaterThanOrEqual(3);
    await page.locator("section.queue").getByRole("button", { name: "Select Pulse" }).first().click();
    const selectedContrast = await page.locator("section.queue .row.selected").evaluate((element) => {
      const foreground = getComputedStyle(element).outlineColor;
      const background = getComputedStyle(document.body).backgroundColor;
      const luminance = (value) => {
        const linear = value.match(/[\d.]+/g).slice(0, 3).map(Number).map((v) => {
          const channel = v / 255;
          return channel <= 0.04045 ? channel / 12.92 : ((channel + 0.055) / 1.055) ** 2.4;
        });
        return 0.2126 * linear[0] + 0.7152 * linear[1] + 0.0722 * linear[2];
      };
      const [a, b] = [luminance(foreground), luminance(background)].sort((x, y) => y - x);
      return { foreground, background, ratio: (a + 0.05) / (b + 0.05) };
    });
    expect(selectedContrast.ratio, `${preference} selected row ${JSON.stringify(selectedContrast)}`).toBeGreaterThanOrEqual(3);
    const disabled = await page.getByRole("button", { name: /Next track/ }).evaluate((element) => {
      const style = getComputedStyle(element);
      const luminance = (value) => {
        const linear = value.match(/[\d.]+/g).slice(0, 3).map(Number).map((v) => {
          const channel = v / 255;
          return channel <= 0.04045 ? channel / 12.92 : ((channel + 0.055) / 1.055) ** 2.4;
        });
        return 0.2126 * linear[0] + 0.7152 * linear[1] + 0.0722 * linear[2];
      };
      const [a, b] = [luminance(style.color), luminance(style.backgroundColor)].sort((x, y) => y - x);
      return { color: style.color, background: style.backgroundColor, ratio: (a + 0.05) / (b + 0.05) };
    });
    expect(disabled.ratio, `${preference} disabled next ${JSON.stringify(disabled)}`).toBeGreaterThanOrEqual(3);
    if (testInfo.project.name === "narrow") await page.getByRole("tab", { name: "Library" }).click();
  }
});


test("hover, pressed, focus, and Windows high contrast keep visible states", async ({ page }, testInfo) => {
  await page.goto("/tests/ui/");
  for (const preference of ["dark", "light"]) {
    await chooseTheme(page, preference);
    const menuAction = page.locator(".overflow > .menu").getByRole("button", { name: "Show log" });
    const menuBounds = await menuAction.boundingBox();
    await page.mouse.move(menuBounds.x + menuBounds.width / 2, menuBounds.y + menuBounds.height / 2);
    await page.mouse.down();
    const menuPressed = await menuAction.evaluate((element) => {
      const style = getComputedStyle(element);
      const luminance = (value) => {
        const linear = value.match(/[\d.]+/g).slice(0, 3).map(Number).map((v) => {
          const channel = v / 255;
          return channel <= 0.04045 ? channel / 12.92 : ((channel + 0.055) / 1.055) ** 2.4;
        });
        return 0.2126 * linear[0] + 0.7152 * linear[1] + 0.0722 * linear[2];
      };
      const [a, b] = [luminance(style.color), luminance(style.backgroundColor)].sort((x, y) => y - x);
      return { color: style.color, background: style.backgroundColor, ratio: (a + 0.05) / (b + 0.05) };
    });
    expect(menuPressed.ratio, `${preference} menu pressed ${JSON.stringify(menuPressed)}`).toBeGreaterThanOrEqual(4.5);
    await page.mouse.move(0, 0);
    await page.mouse.up();
    await page.keyboard.press("Escape");
    await expect(page.locator(".overflow > .menu")).toHaveCount(0);
    await page.evaluate(async () => {
      const { store } = await import("/src/lib/state.svelte.ts");
      const player = {
        ...store.player,
        last_transition: { from: "/fixture/music/track-1.mp3", to: "/fixture/music/track-2.mp3", automatic: true, seconds_ago: 1 },
      };
      store.player = player;
      window.__uiFixture.setReply("player_state", player);
    });
    const flag = page.getByRole("toolbar", { name: "Playback controls" }).getByRole("button", { name: /This transition is wrong/ });
    await expect(flag).toBeEnabled();
    const flagContrast = () => flag.evaluate((element) => {
      const style = getComputedStyle(element);
      const canvas = document.createElement("canvas");
      canvas.width = canvas.height = 1;
      const context = canvas.getContext("2d");
      const luminance = (color) => {
        context.clearRect(0, 0, 1, 1);
        context.fillStyle = color;
        context.fillRect(0, 0, 1, 1);
        const rgba = context.getImageData(0, 0, 1, 1).data;
        if (rgba[3] !== 255) throw new Error(`Expected opaque flag color: ${color}`);
        const linear = Array.from(rgba).slice(0, 3).map((value) => {
          const channel = value / 255;
          return channel <= 0.04045 ? channel / 12.92 : ((channel + 0.055) / 1.055) ** 2.4;
        });
        return 0.2126 * linear[0] + 0.7152 * linear[1] + 0.0722 * linear[2];
      };
      const [a, b] = [luminance(style.color), luminance(style.backgroundColor)].sort((x, y) => y - x);
      return { color: style.color, background: style.backgroundColor, ratio: (a + 0.05) / (b + 0.05) };
    });
    await flag.hover();
    const flagHover = await flagContrast();
    const flagBounds = await flag.boundingBox();
    await page.mouse.move(flagBounds.x + flagBounds.width / 2, flagBounds.y + flagBounds.height / 2);
    await page.mouse.down();
    const flagPressed = await flagContrast();
    await page.mouse.move(0, 0);
    await page.mouse.up();
    await testInfo.attach(`${preference}-flag-states`, { body: JSON.stringify({ hover: flagHover, pressed: flagPressed }), contentType: "application/json" });
    expect(flagHover.ratio, `${preference} flag hover ${JSON.stringify(flagHover)}`).toBeGreaterThanOrEqual(4.5);
    expect(flagPressed.ratio, `${preference} flag pressed ${JSON.stringify(flagPressed)}`).toBeGreaterThanOrEqual(4.5);
    const button = page.getByRole("button", { name: "Start" });
    const idle = await button.evaluate((element) => getComputedStyle(element).backgroundColor);
    await button.hover();
    const hover = await button.evaluate((element) => getComputedStyle(element).backgroundColor);
    expect(hover, `${preference} hover`).not.toBe(idle);
    const bounds = await button.boundingBox();
    await page.mouse.move(bounds.x + bounds.width / 2, bounds.y + bounds.height / 2);
    await page.mouse.down();
    const pressed = await button.evaluate((element) => getComputedStyle(element).backgroundColor);
    expect(pressed, `${preference} pressed`).not.toBe(hover);
    await page.mouse.up();
    await button.focus();
    await page.keyboard.press("Space");
    const outline = await button.evaluate((element) => {
      const style = getComputedStyle(element);
      return { width: parseFloat(style.outlineWidth), kind: style.outlineStyle };
    });
    expect(outline, `${preference} keyboard focus`).toEqual({ width: 2, kind: "solid" });
  }
  const search = page.getByRole("combobox", { name: "Search by year, tag or text" });
  const normalBorder = await search.evaluate((element) => getComputedStyle(element).borderColor);
  await page.emulateMedia({ contrast: "more" });
  const stronger = await search.evaluate((element) => ({
    enabled: matchMedia("(prefers-contrast: more)").matches,
    border: getComputedStyle(element).borderColor,
  }));
  expect(stronger.enabled).toBe(true);
  expect(stronger.border).not.toBe(normalBorder);
  await page.emulateMedia({ forcedColors: "active", contrast: "more" });
  if (testInfo.project.name === "narrow") await page.getByRole("tab", { name: "Up next" }).click();
  const queue = page.locator("section.queue");
  await queue.getByRole("button", { name: "Select Pulse" }).first().click();
  const selected = queue.locator(".row.selected");
  await expect(selected).toBeVisible();
  await selected.locator(".row-select").hover();
  const colors = await selected.evaluate((element) => {
    const row = getComputedStyle(element);
    const button = getComputedStyle(element.querySelector("button"));
    const probe = document.createElement("span");
    probe.style.cssText = "color:ButtonText;background:ButtonFace";
    element.append(probe);
    const system = getComputedStyle(probe);
    const result = { forced: matchMedia("(forced-colors: active)").matches, outline: row.outlineStyle, width: parseFloat(row.outlineWidth), buttonColor: button.color, buttonBackground: button.backgroundColor, systemColor: system.color, systemBackground: system.backgroundColor };
    probe.remove();
    return result;
  });
  expect(colors.forced).toBe(true);
  expect(colors.outline).toBe("solid");
  expect(colors.width).toBeGreaterThanOrEqual(2);
  expect(colors.buttonColor).not.toBe(colors.buttonBackground);
  expect(colors.buttonColor).toBe(colors.systemColor);
  expect(colors.buttonBackground).toBe(colors.systemBackground);
  const path = testInfo.outputPath(`${testInfo.project.name}-forced-colors.png`);
  await page.screenshot({ path, animations: "disabled" });
  await testInfo.attach("forced-colors", { path, contentType: "image/png" });
});

test("forced colors release restores readable dark, light, and system surfaces", async ({ page }, testInfo) => {
  await page.goto("/tests/ui/");
  await chooseTheme(page, "light");
  await page.emulateMedia({ forcedColors: "active", contrast: "more" });
  await expect.poll(() => page.evaluate(() => matchMedia("(forced-colors: active)").matches)).toBe(true);
  await page.reload();
  await page.emulateMedia({ forcedColors: "none", contrast: "no-preference" });
  await expect.poll(() => page.evaluate(() => matchMedia("(forced-colors: active)").matches)).toBe(false);
  await page.evaluate(async () => {
    const { store } = await import("/src/lib/state.svelte.ts");
    store.queue = {
      ...store.queue,
      source: { playlist_id: null, generation: 3, revision: 5 },
      playlist: null,
      reserved: { entry_id: "theme-reserved", path: "/fixture/music/track-1.mp3", origin: "manual" },
      pending: [{ entry_id: "theme-pending", path: "/fixture/music/track-2.mp3", origin: "automatic" }],
      reserved_prepared: false,
    };
    window.__uiFixture.setReply("queue_state", store.queue);
  });

  const queue = page.locator("section.queue");
  const themes = [
    { preference: "dark", systemColorScheme: "dark" },
    { preference: "light", systemColorScheme: "light" },
    { preference: "system", systemColorScheme: "dark" },
    { preference: "system", systemColorScheme: "light" },
  ];
  for (const { preference, systemColorScheme } of themes) {
    await page.emulateMedia({ forcedColors: "none", contrast: "no-preference", colorScheme: systemColorScheme });
    await chooseTheme(page, preference);
    const expectedTheme = preference === "system" ? systemColorScheme : preference;
    await expect(page.locator("html")).toHaveAttribute("data-theme", expectedTheme);
    await page.keyboard.press("Escape");
    await expect(page.locator(".overflow > .menu")).toHaveCount(0);
    if (testInfo.project.name === "narrow") await page.getByRole("tab", { name: "Up next" }).click();
    await queue.getByRole("button", { name: "Select Pulse" }).click();
    await page.getByRole("button", { name: "menu" }).click();
    const surfaces = await measureNormalThemeSurfaces(page);
    expect(surfaces.root).toMatchObject({
      theme: expectedTheme,
      dark: expectedTheme === "dark",
      colorScheme: expectedTheme,
      forced: false,
      forcedColorAdjust: "auto",
    });
    assertContrast(surfaces.body, `${expectedTheme} body`, 7);
    assertContrast(surfaces.title, `${expectedTheme} library title`, 7);
    assertContrast(surfaces.heading, `${expectedTheme} library heading`, 7);
    assertContrast(surfaces.menu, `${expectedTheme} theme menu`, 7);
    assertContrast(surfaces.input.text, `${expectedTheme} search input`, 7);
    assertContrast(surfaces.input.border, `${expectedTheme} search border`, 3);
    assertContrast(surfaces.selection, `${expectedTheme} selected queue row`, 3);
    assertContrast(surfaces.status, `${expectedTheme} queue status`, 4.5);

    await page.keyboard.press("Escape");
    await expect(page.locator(".overflow > .menu")).toHaveCount(0);
    await queue.getByRole("button", { name: "Playlist actions" }).click();
    await queue.getByRole("button", { name: "Save queue as playlist" }).click();
    const dialog = queue.getByRole("dialog", { name: "Save queue as playlist" });
    await expect(dialog).toBeVisible();
    const dialogColors = await measureNormalThemeDialog(page);
    assertContrast(dialogColors.heading, `${expectedTheme} dialog heading`, 7);
    assertContrast(dialogColors.label, `${expectedTheme} dialog label`, 7);
    assertContrast(dialogColors.input.text, `${expectedTheme} dialog input`, 7);
    assertContrast(dialogColors.input.border, `${expectedTheme} dialog input border`, 3);
    const path = testInfo.outputPath(`${testInfo.project.name}-forced-colors-off-${preference}-${systemColorScheme}.png`);
    await page.screenshot({ path, animations: "disabled" });
    await testInfo.attach(`forced-colors-off-${preference}-${systemColorScheme}`, { path, contentType: "image/png" });
    await page.keyboard.press("Escape");
    await expect(dialog).toHaveCount(0);
  }
});

test("forced colors release preserves the system-light body canvas", async ({ page }, testInfo) => {
  const { baseline, repeat, released } = await normalAndReleasedBodyCanvases(page);
  await testInfo.attach("system-light-body-canvas-baseline", { body: baseline, contentType: "image/png" });
  await testInfo.attach("system-light-body-canvas-released", { body: released, contentType: "image/png" });
  expect(Buffer.compare(repeat, baseline), "normal system-light canvas must be deterministic").toBe(0);
  expect(Buffer.compare(released, baseline), "forced-colors release must restore the system-light body canvas").toBe(0);
});


test("the whole visible player meets axe color contrast", async ({ page }, testInfo) => {
  await page.goto("/tests/ui/");
  for (const preference of ["dark", "light"]) {
    await chooseTheme(page, preference);
    await page.getByRole("button", { name: "menu" }).click();
    const result = await new AxeBuilder({ page }).withRules(["color-contrast"]).analyze();
    await testInfo.attach(`${preference}-whole-player-axe`, {
      body: JSON.stringify({ violations: result.violations, incomplete: result.incomplete }, null, 2),
      contentType: "application/json",
    });
    expect(result.violations, `${preference} player contrast`).toEqual([]);
    const incomplete = result.incomplete.filter((item) => item.id === "color-contrast");
    expect(incomplete, `${preference} unmeasured icons`).toHaveLength(1);
    const expectedIcons = [{ target: [".menu-btn"], reason: "nonBmp" }];
    if (testInfo.project.name === "desktop") expectedIcons.push({ target: [".menu"], reason: "nonBmp" });
    expect(incomplete[0].nodes.map((node) => ({ target: node.target, reason: node.any[0]?.data?.messageKey }))).toEqual(expectedIcons);
    const menuIcon = await page.locator(".overflow .menu-btn").evaluate((element) => {
      const color = getComputedStyle(element).color;
      const background = getComputedStyle(document.body).backgroundColor;
      const luminance = (value) => {
        const linear = value.match(/[\d.]+/g).slice(0, 3).map(Number).map((v) => {
          const channel = v / 255;
          return channel <= 0.04045 ? channel / 12.92 : ((channel + 0.055) / 1.055) ** 2.4;
        });
        return 0.2126 * linear[0] + 0.7152 * linear[1] + 0.0722 * linear[2];
      };
      const [a, b] = [luminance(color), luminance(background)].sort((x, y) => y - x);
      return { color, background, ratio: (a + 0.05) / (b + 0.05) };
    });
    expect(menuIcon.ratio, `${preference} overflow icon ${JSON.stringify(menuIcon)}`).toBeGreaterThanOrEqual(3);
  }
});


test("saved theme is applied before the app module runs", async ({ page }) => {
  await page.addInitScript((key) => { if (localStorage.getItem(key) === null) localStorage.setItem(key, "light"); }, themeKey);
  await page.route("**/src/main.ts", (route) => route.fulfill({ body: "" }));
  await page.goto("/");
  await expect(page.locator("html")).toHaveAttribute("data-theme", "light");
  await expect(page.locator("html")).not.toHaveClass(/dark/);
  expect(await page.locator("html").evaluate((element) => element.style.colorScheme)).toBe("light");
  await page.emulateMedia({ colorScheme: "light" });
  await page.evaluate((key) => localStorage.setItem(key, "system"), themeKey);
  await page.reload();
  await expect(page.locator("html")).toHaveAttribute("data-theme", "light");
  await page.emulateMedia({ colorScheme: "dark" });
  await page.reload();
  await expect(page.locator("html")).toHaveAttribute("data-theme", "dark");
  await expect(page.locator("html")).toHaveClass(/dark/);
  expect(await page.locator("html").evaluate((element) => element.style.colorScheme)).toBe("dark");
});
