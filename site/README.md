# gethura.app

The landing page: plain HTML, CSS and one script, no build step. Preview it with

```sh
python3 -m http.server -d site 8000
```

and serve the directory as it is from anywhere that serves static files.

- **The privacy policy** is `privacy.html`, the one copy of it, for hura
  cloud and the relay: the apps and App Store Connect link to it. Change it
  whenever what `services/cloud` (the relay included) stores changes, and move its
  date.
- **The download button** is `download.js`. It guesses the visitor's platform
  from the user agent, then asks GitHub's API for the newest hurad release
  (`hurad-v...`) and the newest desktop release (`desktop-v...`) and points
  the button and the download grid at their files, matched by the names
  `.github/workflows/release-hurad.yml` and `release-desktop.yml` give them. A
  renamed asset needs its pattern in `ASSETS` changed too.
- **The desktop updater** reads `desktop/latest.json` from here. Do not edit
  it: `release-desktop.yml` commits it to `main` once a release is published,
  and every installed Windows app takes its next update from what it says.
  This only works if whatever serves gethura.app redeploys on a push to
  `main`; the app falls back to the same file on raw.githubusercontent.com. Without the script, or without an answer from
  GitHub, every link goes to the releases page.
- **The docs** are `docs/`, rendered from `../docs/*.md` by
  `scripts/build-docs.py`, which needs nothing but Python 3. Every page in
  `docs/` except `docs.css` and `docs.js` is written by it, `search.json`
  included, so change the Markdown and run the script rather than editing
  the HTML; `site:docs` (`--check`) fails when the two have drifted. The
  sidebar's order and groups are `NAV` at the top of the script, and a doc
  missing from it, or a link to a heading that is not there, stops the
  build. A link to another doc goes to its page; a link to anything else in
  the repository goes to GitHub. Heading ids are GitHub's, so `#anchors`
  agree between the two. Pictures in `docs/images/` are copied to
  `docs/images/` here; a doc can also show one of the landing page's as
  `../site/images/…`, which works on GitHub and here alike.
- **The motion** is `motion.js` and CSS. Anything marked `data-reveal` fades
  up the first time it scrolls into view. The inline script in `index.html` adds
  the `js` class that hides those elements at first, so without the script, or
  with reduced motion turned on, nothing is hidden. The hero window settles flat
  as you scroll, using CSS scroll-driven animations where the browser has them.
- **The iPhone app** has no public link yet. When it is on the App Store, set
  `APP_STORE` in `download.js` and both iPhone buttons start pointing there.
- **The screenshots** are of the real apps, run against `scripts/fake-hurad.py`,
  which stands in for a server and for hura cloud. The desktop's, here and in
  `docs/images/`, are each a scene in `apps/desktop/shots/scenes.js`, and
  `node apps/desktop/shots/take.mjs [scene ...]` retakes them on a Mac: it
  builds the app, runs it against the fake, drives the page from inside and
  captures the window at 1280×800 points. `ios-*.png` are taken by hand, an
  iPhone 17 Pro simulator's screen against the same fake (it prints the launch
  line; `-HuraOpen` goes straight to a screen), scaled to 645 pixels wide.
- **The icon** is `apps/desktop/src-tauri/icons/icon.svg` with its viewBox
  cropped to the tile; the PNGs are scaled from the iOS app's `icon-1024.png`.
