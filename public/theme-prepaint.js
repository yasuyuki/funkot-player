(() => {
  const root = document.documentElement;
  let preference = "light";
  try {
    const stored = localStorage.getItem("funkot-player:theme-preference");
    if (stored === "dark" || stored === "system") preference = stored;
  } catch {
    // Storage can be unavailable in a WebView; the light default remains usable.
  }
  let dark = preference === "dark";
  if (preference === "system") {
    try {
      dark = matchMedia("(prefers-color-scheme: dark)").matches;
    } catch {
      dark = true;
    }
  }
  root.dataset.theme = dark ? "dark" : "light";
  root.classList.toggle("dark", dark);
  root.style.colorScheme = dark ? "dark" : "light";
  try {
    const density = localStorage.getItem("funkot-player:density-preference");
    if (density === "mouse" || density === "touch") root.dataset.density = density;
  } catch {
    // Without storage the control size follows the pointer.
  }
})();
