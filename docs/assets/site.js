// The frame around every page: navigation, theme, contents, search. Pages are readable without it.
(() => {
  "use strict";
  const page = document.documentElement;
  // Where the site starts, seen from this page. Works from a folder as well as from a server.
  const base = new URL("../", document.currentScript.src).href;

  const PAGES = [
    ["User guide", [
      ["guide/install.html", "Install", "device"],
      ["guide/battery.html", "Battery", "bolt"],
      ["guide/lights.html", "Lights", "sun"],
      ["guide/fans.html", "Fans", "fan"],
      ["guide/appearance.html", "Appearance", "sidebar"],
      ["guide/updates.html", "Updates", "next"],
      ["guide/privacy.html", "Privacy and data", "memory"],
      ["guide/troubleshooting.html", "Troubleshooting", "warning"],
    ]],
    ["Reference", [
      ["devices.html", "Devices", "keyboard"],
    ]],
    ["Contributing", [
      ["contribute/architecture.html", "Architecture", "dashboard"],
      ["contribute/messages.html", "Messages", "desk"],
      ["contribute/drivers.html", "Drivers", "mouse"],
      ["contribute/safety.html", "Hardware safety", "warning"],
      ["contribute/cli.html", "Command line", "next"],
      ["contribute/build.html", "Build and test", "settings"],
      ["contribute/releases.html", "Releases", "device"],
    ]],
  ];

  // ---- Theme and palette. Set before the first paint, so nothing flashes.

  // Storage can be blocked. Then a choice lasts until the page is left.
  const store = {
    get(key) { try { return localStorage.getItem(key); } catch { return null; } },
    set(key, value) {
      try { value ? localStorage.setItem(key, value) : localStorage.removeItem(key); } catch { /* as above */ }
    },
  };
  const setLook = (name, value) => {
    if (value) page.dataset[name] = value; else delete page.dataset[name];
    store.set(`deskhub-${name}`, value);
    document.dispatchEvent(new CustomEvent("look"));
  };
  for (const [name, allowed] of [["theme", ["light", "dark"]], ["palette", ["cobalt", "plum", "moss"]]]) {
    const saved = store.get(`deskhub-${name}`);
    if (allowed.includes(saved)) page.dataset[name] = saved;
  }

  // ---- Small helpers, also for diagrams.js

  const h = (tag, attrs = {}, ...children) => {
    const node = document.createElement(tag);
    for (const [name, value] of Object.entries(attrs)) {
      if (name.startsWith("on")) node.addEventListener(name.slice(2), value);
      else if (value !== false && value != null) node.setAttribute(name, value === true ? "" : value);
    }
    node.append(...children.flat().filter((child) => child != null));
    return node;
  };
  const icon = (name) => {
    const holder = document.createElement("span");
    holder.innerHTML = `<svg class="icon" viewBox="0 0 24 24" aria-hidden="true">${window.ICONS?.[name] ?? ""}</svg>`;
    return holder.firstChild;
  };
  /** A drawing of the app. Its lights carry their place, so a wave can cross them. */
  const drawing = (kind) => {
    const art = window.ART[kind];
    const width = Number(art.box.split(" ")[2]);
    const lights = art.lights.map(([x, y, w, height, rx]) =>
      `<rect class="art-light" x="${x}" y="${y}" width="${w}" height="${height}" rx="${rx}" style="--at:${(x / width * 1.4).toFixed(2)}s"/>`);
    return `<svg viewBox="${art.box}" aria-hidden="true"><g class="art-body">${art.body}</g>` +
      `<g>${lights.join("")}</g><g class="art-lines">${art.lines}</g></svg>`;
  };
  // Each one needs its own gradient: one inside a hidden element does not paint.
  const logo = (id) => '<svg viewBox="0 0 32 32" aria-hidden="true"><defs><linearGradient id="' + id + '" x1="0" y1="0" x2="0" y2="1">' +
    '<stop stop-color="#FF8974"/><stop offset="1" stop-color="#E94429"/></linearGradient></defs>' +
    '<rect width="32" height="32" rx="7" fill="url(#' + id + ')"/><g fill="none" stroke="#fff" stroke-width="4" stroke-linejoin="round">' +
    '<path d="M10 8H14A8 8 0 0 1 14 24H10Z" opacity=".45"/><path d="M10 8V24H14A8 8 0 0 0 21.88 17.39" stroke-linecap="round"/></g></svg>';
  window.Site = { h, icon, drawing, setLook, base };

  // ---- The frame

  let brands = 0;
  const brand = () => {
    const link = h("a", { class: "brand", href: `${base}index.html` });
    link.innerHTML = `${logo(`logo-${brands++}`)}DeskHub`;
    return link;
  };
  const themes = () => {
    const choices = [["", "System"], ["light", "Light"], ["dark", "Dark"]];
    const buttons = choices.map(([value, label]) =>
      h("button", { type: "button", onclick: () => setLook("theme", value) }, label));
    const show = () => buttons.forEach((button, at) =>
      button.setAttribute("aria-pressed", String((page.dataset.theme ?? "") === choices[at][0])));
    show();
    document.addEventListener("look", show);
    return h("div", { class: "segments", role: "group", "aria-label": "Theme" }, buttons);
  };
  const mac = /Mac|iPhone|iPad/.test(navigator.platform);
  const finder = () => h("button", { type: "button", class: "find", "aria-label": "Search", onclick: openSearch },
    lens(), h("span", {}, "Search"), h("kbd", {}, mac ? "⌘K" : "Ctrl K"));
  const lens = () => {
    const holder = document.createElement("span");
    holder.innerHTML = '<svg class="icon" viewBox="0 0 24 24" aria-hidden="true"><circle cx="10.5" cy="10.5" r="6.5"/><path d="M15.5 15.5L21 21"/></svg>';
    return holder.firstChild;
  };

  const here = () => location.href.split(/[?#]/)[0].replace(/\/$/, "/index.html");

  function buildSide() {
    const groups = PAGES.map(([title, entries]) => [
      h("h2", {}, title),
      h("ul", {}, entries.map(([path, name, image]) => h("li", {},
        h("a", { href: base + path, "aria-current": here() === base + path && "page" }, icon(image), name)))),
    ]);
    const side = h("aside", { class: "side", id: "side" },
      h("div", { class: "side-top" }, brand(), finder()),
      h("nav", { "aria-label": "Pages" }, groups.flat()),
      h("div", { class: "side-foot" }, themes()));
    const shade = h("div", { class: "shade", hidden: true });
    const menu = h("button", { type: "button", class: "menu", "aria-label": "Menu", "aria-controls": "side", "aria-expanded": "false" }, icon("dashboard"));
    const toggle = (open) => {
      page.classList.toggle("open", open);
      shade.hidden = !open;
      menu.setAttribute("aria-expanded", String(open));
      if (open) side.querySelector("a").focus(); else menu.focus();
    };
    menu.addEventListener("click", () => toggle(!page.classList.contains("open")));
    shade.addEventListener("click", () => toggle(false));
    document.addEventListener("keydown", (event) => {
      if (event.key === "Escape" && page.classList.contains("open")) toggle(false);
    });
    document.querySelector(".skip").after(h("div", { class: "bar" }, brand(), finder(), menu), side, shade);
    const now = side.querySelector("[aria-current]");
    if (now) now.closest("nav").scrollTop = Math.max(0, now.offsetTop - 300);
  }

  function buildContents(text) {
    const headings = [...text.querySelectorAll("h2[id], h3[id]")];
    for (const heading of headings) {
      heading.append(h("a", { class: "anchor", href: `#${heading.id}`, "aria-label": `Link to ${heading.textContent}` }, "#"));
    }
    const main = headings.filter((heading) => heading.tagName === "H2");
    if (main.length < 2) return;
    const links = main.map((heading) => h("a", { href: `#${heading.id}` }, heading.firstChild.textContent));
    text.after(h("nav", { class: "toc", "aria-label": "On this page" }, h("p", {}, "On this page"),
      h("ul", {}, links.map((link) => h("li", {}, link)))));
    const mark = () => {
      let at = main.findLastIndex((heading) => heading.getBoundingClientRect().top < 140);
      if (innerHeight + scrollY >= document.body.scrollHeight - 4) at = main.length - 1;
      links.forEach((link, i) => i === Math.max(at, 0) ? link.setAttribute("aria-current", "true") : link.removeAttribute("aria-current"));
    };
    let asked = false;
    addEventListener("scroll", () => {
      if (asked) return;
      asked = true;
      requestAnimationFrame(() => { asked = false; mark(); });
    }, { passive: true });
    mark();
  }

  function buildNext(text) {
    const all = PAGES.flatMap(([, entries]) => entries);
    const at = all.findIndex(([path]) => here() === base + path);
    if (at < 0) return;
    const link = (entry, label) => entry && h("a", { href: base + entry[0] }, h("span", {}, label), entry[1]);
    text.append(h("nav", { class: "next", "aria-label": "Neighboring pages" }, link(all[at - 1], "Before"), link(all[at + 1], "Next")));
  }

  function buildCopy() {
    for (const pre of document.querySelectorAll("pre")) {
      pre.tabIndex = 0;
      if (!navigator.clipboard || pre.hasAttribute("data-plain")) continue;
      const button = h("button", { type: "button", class: "copy" }, "Copy");
      button.addEventListener("click", async () => {
        try {
          await navigator.clipboard.writeText(pre.textContent.trim());
          button.textContent = "Copied";
        } catch {
          button.textContent = "Not allowed";
        }
        setTimeout(() => { button.textContent = "Copy"; }, 1600);
      });
      const box = h("div", { class: "code" });
      pre.replaceWith(box);
      box.append(pre, button);
    }
  }

  // ---- Search. The index is loaded with the first use.

  let dialog;
  function openSearch() {
    if (!dialog) {
      const input = h("input", { type: "search", placeholder: "Search the documentation", "aria-label": "Search the documentation", autocomplete: "off" });
      const list = h("ul", { class: "hits" });
      dialog = h("dialog", { class: "search", "aria-label": "Search" }, input, list);
      document.body.append(dialog);
      const refresh = () => showHits(list, input.value);
      input.addEventListener("input", refresh);
      dialog.addEventListener("click", (event) => {
        if (event.target === dialog || event.target.closest("a")) dialog.close();
      });
      input.addEventListener("keydown", (event) => {
        const hits = [...list.querySelectorAll("a")];
        const at = hits.findIndex((hit) => hit.classList.contains("now"));
        if (event.key === "Enter" && hits[at]) {
          event.preventDefault();
          hits[at].click();
        }
        const by = { ArrowDown: 1, ArrowUp: -1 }[event.key];
        if (!by || !hits.length) return;
        event.preventDefault();
        hits[at]?.classList.remove("now");
        const next = hits[(at + by + hits.length) % hits.length];
        next.classList.add("now");
        next.scrollIntoView({ block: "nearest" });
      });
      if (!window.SEARCH) {
        const failed = () => list.replaceChildren(h("li", {}, h("p", {}, "The search could not be loaded. Reload the page to try again.")));
        document.head.append(h("script", { src: `${base}assets/search.js`, onload: refresh, onerror: failed }));
      }
      refresh();
    }
    dialog.showModal();
    dialog.querySelector("input").select();
  }

  function showHits(list, query) {
    const words = query.toLowerCase().split(/\s+/).filter(Boolean);
    const say = (text) => list.replaceChildren(h("li", {}, h("p", {}, text)));
    if (!window.SEARCH) return say("Loading.");
    if (!words.length) return say("Type a word, such as “receiver”, “curve” or “profile”.");
    const hits = [];
    for (const [path, name, heading, text] of window.SEARCH) {
      const [title, topic, body] = [name, heading, text].map((part) => part.toLowerCase());
      let score = 0;
      for (const word of words) {
        const found = (topic.includes(word) && 6) + (title.includes(word) && 3) + (body.includes(word) && 1);
        if (!found) { score = 0; break; }
        score += found;
      }
      if (score) hits.push({ score, path, name, heading, text });
    }
    hits.sort((a, b) => b.score - a.score);
    if (!hits.length) return say(`Nothing found for “${query.trim()}”. For a product, search the page Devices.`);
    list.replaceChildren(...hits.slice(0, 20).map(({ path, name, heading, text }, at) => h("li", {},
      h("a", { href: base + path, class: at === 0 ? "now" : null }, h("b", {}, heading === name ? name : `${name}: ${heading}`), h("span", {}, text)))));
  }

  document.addEventListener("keydown", (event) => {
    const typing = event.target.closest?.("input, textarea, select, [contenteditable]");
    if ((event.key === "k" && (event.metaKey || event.ctrlKey)) || (event.key === "/" && !typing)) {
      event.preventDefault();
      openSearch();
    }
  });

  document.addEventListener("DOMContentLoaded", () => {
    if (document.body.classList.contains("home")) {
      document.querySelector(".bar").append(finder(), themes());
    } else {
      buildSide();
      const text = document.querySelector(".text");
      buildContents(text);
      buildNext(text);
    }
    for (const node of document.querySelectorAll("[data-art]")) node.innerHTML = drawing(node.dataset.art) + node.innerHTML;
    for (const node of document.querySelectorAll("[data-icon]")) node.prepend(icon(node.dataset.icon));
    buildCopy();
  });
})();
