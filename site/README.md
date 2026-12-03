# gethura.app

The landing page: plain HTML, CSS and one script, no build step. Preview it with

```sh
python3 -m http.server -d site 8000
```

and serve the directory as it is from anywhere that serves static files.

- **The privacy policy** is `privacy.html`, the one copy of it, for hura
  cloud and the relay: the apps and App Store Connect link to it. Change it
  whenever what `services/cloud` or `services/relay/` stores changes, and move its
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
  `main`, so the release asks Coolify to redeploy as well
  (`COOLIFY_SITE_DEPLOY_URL`, the site's deploy webhook, and `COOLIFY_TOKEN`)
  and fails if gethura.app does not serve the new version within ten minutes.
  The app falls back to the same file on raw.githubusercontent.com only when
  gethura.app does not answer: a stale answer is still an answer. Without the script, or without an answer from
  GitHub, every link goes to the releases page.
- **The motion** is `motion.js` and CSS. Anything marked `data-reveal` fades
  up the first time it scrolls into view. The inline script in `index.html` adds
  the `js` class that hides those elements at first, so without the script, or
  with reduced motion turned on, nothing is hidden. The hero window settles flat
  as you scroll, using CSS scroll-driven animations where the browser has them.
- **The iPhone app** has no public link yet. When it is on the App Store, set
  `APP_STORE` in `download.js` and both iPhone buttons start pointing there.
- **The screenshots** are of the real apps, run against `scripts/fake-hurad.py`,
  which stands in for a server and for hura cloud and prints how to launch each
  app against it. `desktop-*.png` are the desktop window, captured with
  `screencapture -o -l <window id>` at 1280×800 points; `ios-*.png` are an
  iPhone 17 Pro simulator's, scaled to 645 pixels wide. The desktop selects the
  first worktree in the list, which `FAKE_FIRST=<name>` decides.
- **The icon** is `apps/desktop/src-tauri/icons/icon.svg` with its viewBox
  cropped to the tile; the PNGs are scaled from the iOS app's `icon-1024.png`.
