// The table of the page Devices. Its rows come from devices.js, which scripts/docs.py writes.
(() => {
  "use strict";
  const { h, icon } = window.Site;
  const STEP = 60;
  const KINDS = { keyboard: "Keyboards", mouse: "Mice", headset: "Headsets", gamepad: "Controllers", lighting: "Lighting", memory: "Memory", graphics: "Graphics cards", device: "Other" };
  const DOES = [["b", "Battery"], ["l", "Lights"], ["f", "Fans"]];
  // Tried ones first. Otherwise the order of the file, by name.
  const rows = window.DEVICES.map((row) => [row, `${row[0]} ${row[5]} ${row[6]}`.toLowerCase()])
    .sort(([a], [b]) => Number(b[3]) - Number(a[3]));
  const table = document.getElementById("table"), body = table.querySelector("tbody");
  const count = document.getElementById("count"), more = document.getElementById("more");

  // The search is part of the address, so that a result can be shared.
  const address = new URLSearchParams(location.search);
  const input = h("input", { type: "search", placeholder: "Name, brand or USB number", "aria-label": "Search devices", autocomplete: "off", value: address.get("q") ?? "" });
  const kinds = Object.keys(KINDS).filter((kind) => rows.some(([row]) => row[1] === kind));
  let kind = "", tried = false, shown = STEP;
  const press = (label, on, act) => {
    const button = h("button", { type: "button", "aria-pressed": String(on) }, label);
    button.addEventListener("click", () => act(button));
    return button;
  };
  const kindButtons = [["", "All"], ...kinds.map((id) => [id, KINDS[id]])].map(([id, label]) => press(label, id === kind, (button) => {
    kind = id;
    kindButtons.forEach((other) => other.setAttribute("aria-pressed", String(other === button)));
    draw(true);
  }));
  const only = press("Only tried ones", false, (button) => {
    tried = !tried;
    button.setAttribute("aria-pressed", String(tried));
    draw(true);
  });
  document.getElementById("filters").append(input,
    h("div", { class: "options", role: "group", "aria-label": "Kind" }, kindButtons), h("div", { class: "options" }, only));

  const state = (row) => row[3] ? h("span", { class: "tag yes" }, "Tried on hardware")
    : h("span", { class: "tag" }, row[4] === "usb" ? "Turned on by hand" : "Experimental");
  const line = ([row]) => {
    const [name, type, does, , , ids, note] = row;
    const about = [ids.split(" ").slice(0, 4).join(", ") + (ids.split(" ").length > 4 ? " and more" : ""), note].filter(Boolean).join(". ");
    return h("tr", {}, h("td", {}, icon(type), " ", name, about && h("small", {}, about)),
      h("td", {}, state(row)),
      DOES.map(([letter, label]) => h("td", {}, does.includes(letter) ? "Yes" : h("span", { class: "quiet", "aria-label": `No ${label.toLowerCase()}` }, "–"))));
  };

  function draw(fresh) {
    if (fresh) shown = STEP;
    const words = input.value.toLowerCase().split(/\s+/).filter(Boolean);
    const found = rows.filter(([row, text]) => (!kind || row[1] === kind) && (!tried || row[3]) && words.every((word) => text.includes(word)));
    body.replaceChildren(...found.slice(0, shown).map(line));
    table.hidden = !found.length;
    more.hidden = found.length <= shown;
    count.textContent = found.length
      ? `${found.length.toLocaleString("en")} ${found.length === 1 ? "entry" : "entries"}${found.length > shown ? `, the first ${shown} are shown` : ""}.`
      : "Nothing found. Try the brand alone, or the USB number of the device.";
  }
  input.addEventListener("input", () => {
    draw(true);
    const url = new URL(location.href);
    input.value ? url.searchParams.set("q", input.value) : url.searchParams.delete("q");
    // Some browsers refuse this for files.
    try { history.replaceState(null, "", url); } catch { /* the search works without it */ }
  });
  more.addEventListener("click", () => { shown += STEP * 2; draw(false); });
  draw(true);
})();
