// The Windows setup's page. See `src-tauri/src/main.rs` for what the setup is
// and `Setup.tsx` for its screens.
//
// The app's own stylesheet, fonts and components, imported from `src/` rather
// than copied: the setup is the first thing of hura's anyone on Windows sees,
// and it should be Grove because it is the same palette, type and controls,
// not because someone matched them by eye once.

import React from "react";
import ReactDOM from "react-dom/client";

import "@fontsource-variable/mona-sans/standard.css";
import "@fontsource-variable/source-serif-4/opsz.css";
import "../src/style.css";
// After the stylesheet: see the note at the top of tailwind.css.
import "./tailwind.css";
import "./setup.css";

import { Setup } from "./Setup";

// Light or dark as the system is, which is the app's own default. Before the
// first render, so it does not draw once in the wrong palette.
const dark = window.matchMedia("(prefers-color-scheme: dark)");
const paint = () => {
  document.documentElement.dataset.theme = dark.matches ? "dark" : "light";
};
paint();
dark.addEventListener("change", paint);

ReactDOM.createRoot(document.getElementById("root")!).render(
  <React.StrictMode>
    <Setup />
  </React.StrictMode>,
);
