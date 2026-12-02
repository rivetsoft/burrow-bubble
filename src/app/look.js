"use strict";
// The look and light or dark are set before the page draws, so it never flashes the other one.
// ?look=retro and ?theme=light pick them for one visit (and screenshots); Server keeps a choice.
(function () {
  const q = new URLSearchParams(location.search);
  let look = q.get("look"), theme = q.get("theme");
  try {
    look = look || localStorage.getItem("rivet-cloud-look");
    theme = theme || localStorage.getItem("rivet-cloud-theme");
  } catch (e) {}
  if (look !== "retro") look = "modern";
  if (theme !== "light" && theme !== "dark") theme = matchMedia("(prefers-color-scheme: light)").matches ? "light" : "dark";
  document.documentElement.dataset.look = look;
  document.documentElement.dataset.theme = theme;
})();
