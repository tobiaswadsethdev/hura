// The docs section's behaviour: the contents as a sheet on a narrow screen,
// the section in view lit up under "On this page", a copy button on every
// block of code, and search over search.json, which scripts/build-docs.py
// writes beside the pages. Without this file each page is still whole: the
// contents sit above it and search is not offered.

const side = document.getElementById("docs-side");
const menu = document.querySelector(".menu-button");

// The contents, behind the menu button where the layout hides them.
function setMenu(open) {
  side.classList.toggle("open", open);
  menu.setAttribute("aria-expanded", String(open));
}
menu.hidden = false;
menu.addEventListener("click", () => setMenu(!side.classList.contains("open")));
side.addEventListener("click", (e) => {
  if (e.target.closest("a")) setMenu(false);
});
// A long list opens with the page it is on in view.
const here = side.querySelector('[aria-current="page"]');
if (here) side.scrollTop = here.offsetTop - side.clientHeight / 2;

// On this page: the last heading above the top of the window is the section
// being read.
const tocLinks = [...document.querySelectorAll(".docs-toc a")];
const headings = tocLinks
  .map((a) => document.getElementById(decodeURIComponent(a.hash.slice(1))))
  .filter(Boolean);
let ticking = false;
function lightToc() {
  ticking = false;
  let current = 0;
  headings.forEach((h, i) => {
    if (h.getBoundingClientRect().top < 120) current = i;
  });
  // At the bottom of the page the last sections never reach the top.
  if (innerHeight + scrollY >= document.documentElement.scrollHeight - 4) current = headings.length - 1;
  tocLinks.forEach((a, i) => a.classList.toggle("active", i === current));
}
if (headings.length) {
  addEventListener("scroll", () => {
    if (!ticking) requestAnimationFrame(lightToc);
    ticking = true;
  }, { passive: true });
  lightToc();
}

// Copy, on every block of code.
document.querySelectorAll(".code").forEach((block) => {
  const button = document.createElement("button");
  button.className = "copy";
  button.type = "button";
  button.textContent = "Copy";
  button.addEventListener("click", async () => {
    try {
      await navigator.clipboard.writeText(block.querySelector("code").textContent);
      button.textContent = "Copied";
      button.classList.add("done");
      setTimeout(() => {
        button.textContent = "Copy";
        button.classList.remove("done");
      }, 1600);
    } catch {
      button.textContent = "Select it";
    }
  });
  block.append(button);
});

// Search. The index is fetched the first time the box opens; each entry is a
// section of a page: p (the page), h (its heading), u (where), t (its text).
const dialog = document.querySelector("dialog.search");
const input = dialog.querySelector("input");
const list = dialog.querySelector(".search-results");
const openButton = document.querySelector(".search-button");
const mac = /Mac|iPhone|iPad/.test(navigator.platform || navigator.userAgent);
openButton.querySelector("kbd").textContent = mac ? "⌘K" : "Ctrl K";
openButton.hidden = false;

let index = null;
let selected = 0;

async function loadIndex() {
  if (index) return index;
  try {
    const res = await fetch("search.json");
    index = await res.json();
  } catch {
    index = [];
  }
  return index;
}

function openSearch() {
  if (dialog.open) return;
  setMenu(false);
  dialog.showModal();
  input.select();
  loadIndex().then(run);
}
openButton.addEventListener("click", openSearch);
addEventListener("keydown", (e) => {
  const typing = /^(INPUT|TEXTAREA|SELECT)$/.test(document.activeElement?.tagName);
  if ((e.key === "k" && (e.metaKey || e.ctrlKey)) || (e.key === "/" && !typing && !dialog.open)) {
    e.preventDefault();
    openSearch();
  }
});
dialog.addEventListener("click", (e) => {
  if (e.target === dialog) dialog.close();
});

// Every word has to be somewhere in the section; a word in its heading counts
// for most, then one in the page's name, then how often the text has it.
function score(entry, words) {
  const h = entry.h.toLowerCase();
  const p = entry.p.toLowerCase();
  const t = entry.t.toLowerCase();
  let total = 0;
  for (const w of words) {
    const inH = h.includes(w);
    const inP = p.includes(w);
    const inT = t.includes(w);
    if (!inH && !inP && !inT) return 0;
    total += (inH ? 12 : 0) + (inP ? 5 : 0) + (inT ? 1 + Math.min(t.split(w).length - 2, 4) * 0.5 : 0);
  }
  if (h.startsWith(words[0])) total += 4;
  if (!entry.h) total -= 2; // a page's opening, before its first heading
  return total;
}

// The text around the first word found, with the words marked.
function fill(el, text, words) {
  const re = new RegExp(`(${words.map((w) => w.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")).join("|")})`, "gi");
  text.split(re).forEach((part, i) => {
    if (i % 2) {
      const mark = document.createElement("mark");
      mark.textContent = part;
      el.append(mark);
    } else {
      el.append(part);
    }
  });
}

function snippet(text, words) {
  const lower = text.toLowerCase();
  const at = Math.min(...words.map((w) => lower.indexOf(w)).filter((i) => i >= 0), text.length);
  const start = Math.max(0, at - 60);
  return (start ? "…" : "") + text.slice(start, start + 220).trim() + (start + 220 < text.length ? "…" : "");
}

function run() {
  const words = input.value.toLowerCase().split(/\s+/).filter(Boolean);
  list.replaceChildren();
  selected = 0;
  if (!words.length || !index) return;
  const hits = index
    .map((entry) => ({ entry, s: score(entry, words) }))
    .filter((x) => x.s > 0)
    .sort((a, b) => b.s - a.s)
    .slice(0, 12);
  if (!hits.length) {
    const li = document.createElement("li");
    li.className = "empty";
    li.textContent = `Nothing in the docs matches “${input.value.trim()}”.`;
    list.append(li);
    return;
  }
  hits.forEach(({ entry }, i) => {
    const li = document.createElement("li");
    const a = document.createElement("a");
    a.href = entry.u;
    a.setAttribute("role", "option");
    a.setAttribute("aria-selected", String(i === 0));
    const where = document.createElement("span");
    where.className = "hit-where";
    where.textContent = entry.p;
    const title = document.createElement("span");
    title.className = "hit-title";
    fill(title, entry.h || entry.p, words);
    const text = document.createElement("span");
    text.className = "hit-text";
    fill(text, snippet(entry.t, words), words);
    a.append(where, title, text);
    a.addEventListener("mousemove", () => select(i));
    a.addEventListener("click", () => dialog.close());
    li.append(a);
    list.append(li);
  });
}

function select(i) {
  const links = [...list.querySelectorAll("a")];
  if (!links.length) return;
  selected = (i + links.length) % links.length;
  links.forEach((a, k) => a.setAttribute("aria-selected", String(k === selected)));
  links[selected].scrollIntoView({ block: "nearest" });
}

input.addEventListener("input", run);
input.addEventListener("keydown", (e) => {
  if (e.key === "ArrowDown" || e.key === "ArrowUp") {
    e.preventDefault();
    select(selected + (e.key === "ArrowDown" ? 1 : -1));
  } else if (e.key === "Enter") {
    const a = list.querySelectorAll("a")[selected];
    if (a) {
      e.preventDefault();
      dialog.close();
      location.href = a.href;
    }
  }
});
