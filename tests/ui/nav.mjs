// One screen at a time: three tabs in the top bar; history and the transition editor open from the ⋯ menu.
const TABS = { library: "Library", queue: "Up next", playlists: "Playlists" };
const MENU_ITEMS = { history: "Play history", flags: "Adjust transitions", all: "Adjust transitions", licenses: "Open source licenses" };

export async function openView(page, view) {
  if (TABS[view]) {
    await page.getByRole("tablist", { name: "Screens" }).getByRole("tab", { name: TABS[view], exact: true }).click();
    return;
  }
  const menu = page.getByRole("button", { name: "menu", exact: true });
  if ((await menu.getAttribute("aria-expanded")) !== "true") await menu.click();
  await page.getByRole("button", { name: MENU_ITEMS[view], exact: true }).click();
  if (view === "all") await page.getByRole("tablist", { name: "Transition views" }).getByRole("tab", { name: "All tracks", exact: true }).click();
}
