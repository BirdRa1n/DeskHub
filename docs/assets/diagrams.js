// The figures that move. Each one fills an element with data-demo. The rules are ported from the
// Rust code named beside them, so a figure behaves as the app does.
(() => {
  "use strict";
  const { h, drawing, setLook } = window.Site;
  const calm = matchMedia("(prefers-reduced-motion: reduce)");
  const NS = "http://www.w3.org/2000/svg";

  const s = (tag, attrs = {}, ...children) => {
    const node = document.createElementNS(NS, tag);
    for (const [name, value] of Object.entries(attrs)) {
      if (name.startsWith("on")) node.addEventListener(name.slice(2), value);
      else if (value != null) node.setAttribute(name, value);
    }
    node.append(...children.flat().filter((child) => child != null));
    return node;
  };
  const clamp = (value, low, high) => Math.min(high, Math.max(low, value));
  const wait = (ms) => new Promise((done) => setTimeout(done, calm.matches ? 0 : ms));

  /** Calls `change` when the figure comes into view and when it leaves. */
  const whenSeen = (node, change) =>
    new IntersectionObserver((entries) => change(entries.at(-1).isIntersecting), { threshold: 0.25 }).observe(node);

  /** A row of buttons of which one is chosen. */
  const options = (label, choices, chosen, pick, kind = "options") => {
    const buttons = choices.map(([value, name, style]) => h("button", {
      type: "button", "aria-pressed": String(value === chosen), "aria-label": style && name, title: style && name, style,
      onclick: () => { choose(value); pick(value); },
    }, style ? null : name));
    const choose = (value) => buttons.forEach((button, at) => button.setAttribute("aria-pressed", String(choices[at][0] === value)));
    const row = h("div", { class: kind, role: "group", "aria-label": label }, buttons);
    row.choose = choose;
    return row;
  };
  const slider = (label, attrs, change) => {
    const output = h("output");
    const input = h("input", { type: "range", ...attrs });
    const show = () => { output.textContent = change(Number(input.value)); };
    input.addEventListener("input", show);
    const row = h("label", {}, label, input, output);
    row.set = (value) => { input.value = value; show(); };
    show();
    return row;
  };

  // ---- Light effects: `frame` in hub-core/src/lighting.rs, places: `Desk` in desk.rs

  const fromHue = (hue) => [0, 2 / 3, 1 / 3].map((shift) => {
    const turn = (((hue + shift) % 1) + 1) % 1;
    return Math.round(clamp(Math.abs(turn * 6 - 3) - 1, 0, 1) * 255);
  });
  const scale = (color, factor) => color.map((c) => Math.round(c * clamp(factor, 0, 1)));
  const hueOf = ([r, g, b]) => {
    const max = Math.max(r, g, b), range = max - Math.min(r, g, b);
    if (!range) return 0;
    const sixths = max === r ? (g - b) / range : max === g ? (b - r) / range + 2 : (r - g) / range + 4;
    return (((sixths / 6) % 1) + 1) % 1;
  };
  const shift = (color, turns) => {
    const max = Math.max(...color), min = Math.min(...color);
    return fromHue(hueOf(color) + turns).map((c) => Math.round(min + (max - min) * c / 255));
  };
  const parse = (hex) => [1, 3, 5].map((at) => parseInt(hex.slice(at, at + 2), 16));

  const MASK = (1n << 64n) - 1n;
  const kept = new Map();
  const random = (a, b) => {
    const key = `${a}:${b}`;
    if (!kept.has(key)) {
      if (kept.size > 20000) kept.clear();
      let z = (((BigInt(a) << 32n) ^ BigInt(b)) + 1n) * 0x9E3779B97F4A7C15n & MASK;
      z = (z ^ (z >> 30n)) * 0xBF58476D1CE4E5B9n & MASK;
      z = (z ^ (z >> 27n)) * 0x94D049BB133111EBn & MASK;
      kept.set(key, Number(z ^ (z >> 31n)) / Number(MASK));
    }
    return kept.get(key);
  };

  const colorAt = ({ effect, color, speed }, battery, x, led, seconds) => {
    const phase = seconds * (0.05 + speed / 100 * 0.45);
    switch (effect) {
      case "off": return [0, 0, 0];
      case "gradient": return shift(color, x * 0.15);
      case "battery": return x <= battery ? fromHue(battery / 3) : [0, 0, 0];
      case "breathing": return scale(color, 0.5 - 0.5 * Math.cos(phase * 2 * Math.PI));
      case "wave": return scale(color, 0.55 + 0.45 * Math.cos((x - phase) * 2 * Math.PI));
      case "rainbow": return fromHue(x - phase);
      case "sparkle": {
        const steps = phase * 6 + random(led, 0);
        return random(led, 1 + Math.floor(steps)) > 0.6 ? scale(color, 1 - steps % 1) : [0, 0, 0];
      }
      default: return color;
    }
  };

  const EFFECTS = [["static", "Static"], ["gradient", "Gradient"], ["battery", "Battery level"], ["breathing", "Breathe"],
    ["wave", "Wave"], ["rainbow", "Rainbow"], ["sparkle", "Sparkle"], ["off", "Off"]];
  const MOVING = ["breathing", "wave", "rainbow", "sparkle"];
  const COLORS = [["#FF7A1A", "Orange"], ["#FFC400", "Amber"], ["#22C55E", "Green"], ["#19B5FF", "Cyan"], ["#2F6BFF", "Blue"], ["#FF3D8B", "Pink"]];
  // Where such devices start, and made-up charges for the effect that shows them.
  const DESK = [["lighting", 40, 20, 1, "Motherboard"], ["memory", 290, 30, 1, "Memory"], ["graphics", 490, 30, 1, "Graphics card"],
    ["headset", 790, 20, .64, "Headset"], ["gamepad", 70, 290, .35, "Controller"], ["keyboard", 320, 280, .82, "Keyboard"], ["mouse", 710, 288, .5, "Mouse"]];

  function desk(root) {
    const look = { effect: root.dataset.effect ?? "wave", color: parse("#FF7A1A"), speed: 40, direction: "right" };
    const svg = s("svg", { class: "desk", viewBox: "0 0 1000 440", role: "group", "aria-label": "A desk with seven devices. Their lights show the chosen effect." });
    const glows = s("defs");
    svg.append(glows);
    const devices = DESK.map(([kind, x, y, battery, name]) => {
      const art = window.ART[kind];
      const [, , width, height] = art.box.split(" ").map(Number);
      // The drawing of the headset has no lights of its own.
      const places = kind === "headset" ? [[14, 116, 18, 34, 8], [138, 116, 18, 34, 8]] : art.lights;
      const stop = s("stop", { "stop-opacity": .5 }), fade = s("stop", { offset: 1, "stop-opacity": 0 });
      glows.append(s("radialGradient", { id: `glow-${kind}` }, stop, fade));
      const glow = s("ellipse", { cx: width / 2, cy: height / 2, rx: width * .85, ry: height * .95, fill: `url(#glow-${kind})` });
      const lights = places.map(([lx, ly, w, lh, rx]) => s("rect", { x: lx, y: ly, width: w, height: lh, rx }));
      const body = s("g", { class: "body" }), edge = s("g", { class: "edge" });
      body.innerHTML = art.body;
      edge.innerHTML = art.lines;
      const group = s("g", { class: "dev", tabindex: 0, role: "button", "aria-label": `${name}. Arrow keys move it.` },
        glow, s("g", { transform: "translate(2 2)" }, body, lights, edge));
      svg.append(group);
      return { x, y, width, height, battery, group, lights, stop, fade, centers: places.map(([lx, , w]) => (lx + 2 + w / 2) / width) };
    });
    const put = (device, x, y) => {
      device.x = clamp(x, 0, 1000 - device.width);
      device.y = clamp(y, 0, 440 - device.height);
      device.group.setAttribute("transform", `translate(${device.x} ${device.y})`);
    };

    let seconds = 0.9;
    const paint = () => {
      const all = [Math.min(...devices.map((d) => d.x)), Math.min(...devices.map((d) => d.y)),
        Math.max(...devices.map((d) => d.x + d.width)), Math.max(...devices.map((d) => d.y + d.height))];
      devices.forEach((device, number) => {
        const along = (center) => {
          const flat = (device.x + center * device.width - all[0]) / (all[2] - all[0]);
          const tall = (device.y + device.height / 2 - all[1]) / (all[3] - all[1]);
          return { right: flat, left: 1 - flat, down: tall, up: 1 - tall }[look.direction];
        };
        const sum = [0, 0, 0];
        device.lights.forEach((light, at) => {
          const color = colorAt(look, device.battery, along(device.centers[at]), at + number * 100, seconds);
          light.setAttribute("fill", color.some((c) => c > 6) ? `rgb(${color})` : "#33363A");
          color.forEach((c, i) => { sum[i] += c / device.lights.length; });
        });
        device.stop.setAttribute("stop-color", `rgb(${sum.map(Math.round)})`);
        device.fade.setAttribute("stop-color", `rgb(${sum.map(Math.round)})`);
      });
    };

    for (const device of devices) {
      put(device, device.x, device.y);
      let from = null;
      const at = (event) => new DOMPoint(event.clientX, event.clientY).matrixTransform(svg.getScreenCTM().inverse());
      device.group.addEventListener("pointerdown", (event) => {
        const point = at(event);
        from = [point.x - device.x, point.y - device.y];
        device.group.setPointerCapture(event.pointerId);
        device.group.classList.add("held");
      });
      device.group.addEventListener("pointermove", (event) => {
        if (!from) return;
        const point = at(event);
        put(device, point.x - from[0], point.y - from[1]);
        paint();
      });
      for (const end of ["pointerup", "pointercancel"]) {
        device.group.addEventListener(end, () => { from = null; device.group.classList.remove("held"); });
      }
      device.group.addEventListener("keydown", (event) => {
        const by = { ArrowLeft: [-10, 0], ArrowRight: [10, 0], ArrowUp: [0, -10], ArrowDown: [0, 10] }[event.key];
        if (!by) return;
        event.preventDefault();
        put(device, device.x + by[0], device.y + by[1]);
        paint();
      });
    }

    // 20 frames per second, as the agent sends them, and none while nobody looks.
    let playing = !calm.matches, seen = false, last = 0, timer = 0;
    const run = () => {
      const wanted = playing && seen && MOVING.includes(look.effect);
      if (wanted && !timer) {
        last = performance.now();
        timer = setInterval(() => {
          const now = performance.now();
          if (!document.hidden) seconds += (now - last) / 1000;
          last = now;
          paint();
        }, 50);
      } else if (!wanted && timer) {
        clearInterval(timer);
        timer = 0;
      }
      play.textContent = playing ? "Pause" : "Play";
      play.disabled = !MOVING.includes(look.effect);
    };
    const change = (part) => { Object.assign(look, part); paint(); run(); };
    const play = h("button", { type: "button", class: "button", onclick: () => { playing = !playing; run(); } });
    root.append(svg, h("div", { class: "controls" },
      options("Effect", EFFECTS, look.effect, (effect) => change({ effect })),
      options("Color", COLORS.map(([hex, name]) => [hex, name, `background:${hex}`]), "#FF7A1A", (hex) => change({ color: parse(hex) }), "swatches"),
      options("Direction", [["right", "Right"], ["left", "Left"], ["down", "Down"], ["up", "Up"]], look.direction, (direction) => change({ direction })),
      slider("Speed", { min: 0, max: 100, value: look.speed }, (speed) => { look.speed = speed; return `${speed}%`; }),
      play));
    whenSeen(svg, (now) => { seen = now; run(); });
    paint();
    run();
  }

  // ---- The way of a request through the processes

  const BOXES = {
    ui: [20, 20, 170, 66, "Window", "hub-ui"],
    cli: [410, 20, 170, 66, "Command line", "hub-cli"],
    agent: [205, 160, 190, 74, "Agent", "hub-agent"],
    usb: [20, 300, 170, 66, "USB lights", "hub-usb-lights"],
    helper: [410, 300, 170, 66, "Helper", "hub-helper"],
    hid: [205, 420, 190, 66, "Your devices", "USB, Bluetooth"],
    inside: [410, 420, 170, 66, "In the computer", "fans, memory, card"],
  };
  const WIRES = {
    ui: "M105 86V122H270V160", cli: "M495 86V122H330V160", usb: "M225 234V268H105V300", hid: "M300 234V420",
    helper: "M375 234V268H495V300", usbhid: "M105 366V453H205", inside: "M495 366V420",
  };
  // Each step: what is said, which box works, and the wire on the way there, "-" for backwards.
  const STORIES = {
    battery: ["Read a battery", ["ui", "cli"], [
      ["The pause of 5 minutes is over, so the agent wakes up.", "agent"],
      ["A driver that knows this exact receiver asks for the level.", "hid", "hid"],
      ["The device answers with 82%.", "agent", "-hid"],
      ["The level is saved, and the snapshot gets a new revision.", "agent"],
      ["An open window was waiting for that and draws it. Then all is quiet again.", "ui", "-ui"],
    ]],
    light: ["Choose an effect", ["cli", "helper", "usb"], [
      ["You choose Wave for the mouse.", "ui"],
      ["The window sends the choice, not the colors.", "agent", "ui"],
      ["The agent looks for OpenRGB, SignalRGB and the maker's program. None runs.", "agent"],
      ["It computes the frames and sends up to 20 per second.", "hid", "hid"],
      ["A device with effects of its own gets one command instead, and then nothing.", "hid"],
    ]],
    memory: ["Light the memory", ["cli", "usb"], [
      ["You choose a color for the RGB memory.", "ui"],
      ["The window tells the agent.", "agent", "ui"],
      ["The agent has no right to reach memory. It asks the helper to apply an effect to a part, by name.", "helper", "helper"],
      ["The guard checks every transfer before it reaches the bus.", "helper"],
      ["The modules change their color. After 5 minutes without a request the helper ends.", "inside", "inside"],
    ]],
    fan: ["Control a fan", ["cli", "usb"], [
      ["You draw a curve for a fan.", "ui"],
      ["The agent saves it.", "agent", "ui"],
      ["It repeats all rules to the helper every 10 seconds. That is also the sign of life.", "helper", "helper"],
      ["The helper reads the temperature every 2 seconds and sets the speed by itself.", "inside", "inside"],
      ["If the agent falls silent for 30 seconds, the fan goes back to the computer.", "inside"],
    ]],
    borrowed: ["Use OpenRGB's controllers", ["cli", "helper"], [
      ["You turn on a device that only OpenRGB knows, on its page.", "ui"],
      ["The agent saves the product number.", "agent", "ui"],
      ["Only now it starts hub-usb-lights, and names the products that may be opened.", "usb", "usb"],
      ["The gate hides every other device from the controllers.", "usb"],
      ["The device is opened and lit. If this process crashes, nothing else does.", "hid", "usbhid"],
    ]],
  };

  function processes(root) {
    const wires = Object.fromEntries(Object.entries(WIRES).map(([name, d]) => [name, s("path", { class: "wire", d })]));
    const boxes = Object.fromEntries(Object.entries(BOXES).map(([name, [x, y, w, height, title, sub]]) => [name,
      s("g", {}, s("rect", { class: "box", x, y, width: w, height, rx: 12 }),
        s("text", { class: "name", x: x + w / 2, y: y + height / 2 - 3, "text-anchor": "middle" }, title),
        s("text", { class: "sub", x: x + w / 2, y: y + height / 2 + 18, "text-anchor": "middle" }, sub))]));
    const packet = s("circle", { class: "packet", r: 9, opacity: 0 });
    const svg = s("svg", { class: "procs", viewBox: "0 0 600 506", role: "img", "aria-label": "The processes of DeskHub. The steps beside the picture say what happens." },
      Object.values(wires), packet, Object.values(boxes));
    const list = h("ol", { "aria-live": "off" });
    let turn = 0;
    const travel = (name) => new Promise((done) => {
      const wire = wires[name.replace("-", "")];
      const length = wire.getTotalLength(), start = performance.now(), back = name[0] === "-";
      if (calm.matches) return done();
      const mine = turn;
      const move = (now) => {
        const part = clamp((now - start) / 750, 0, 1), eased = part * part * (3 - 2 * part);
        const point = wire.getPointAtLength(length * (back ? 1 - eased : eased));
        packet.setAttribute("cx", point.x);
        packet.setAttribute("cy", point.y);
        packet.setAttribute("opacity", part < 1 ? 1 : 0);
        if (part < 1 && mine === turn) requestAnimationFrame(move); else done();
      };
      requestAnimationFrame(move);
    });
    const tell = async (name) => {
      const mine = ++turn;
      const [, off, steps] = STORIES[name];
      for (const [id, box] of Object.entries(boxes)) box.setAttribute("class", off.includes(id) ? "off" : "");
      const items = steps.map(([text]) => h("li", {}, text));
      list.replaceChildren(...items);
      for (const [at, [, box, wire]] of steps.entries()) {
        if (wire) await travel(wire);
        if (mine !== turn) return;
        for (const other of Object.values(boxes)) other.classList.remove("now");
        boxes[box].classList.add("now");
        items.forEach((item, i) => { item.className = i < at ? "done" : i === at ? "now" : ""; });
        await wait(1900);
        if (mine !== turn) return;
      }
      boxes[steps.at(-1)[1]].classList.remove("now");
      items.forEach((item) => { item.className = "done"; });
    };
    const first = root.dataset.story ?? "battery";
    let chosen = first;
    root.append(h("div", { class: "split" }, h("div", { class: "plot" }, svg), list),
      h("div", { class: "controls" }, options("What happens", Object.entries(STORIES).map(([id, [name]]) => [id, name]), first, (name) => { chosen = name; tell(name); }),
        h("button", { type: "button", class: "button", onclick: () => tell(chosen) }, "Play again")));
    list.append(...STORIES[first][2].map(([text]) => h("li", {}, text)));
    let told = false;
    whenSeen(svg, (now) => { if (now && !told) { told = true; tell(chosen); } });
  }

  // ---- A fan curve: `percent_at` in hub-core/src/fan.rs and `tick` in hub-fans/src/control.rs

  const FAN = '<svg class="turn" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">';

  function curve(root) {
    const MINIMUM = 30, LIMIT = 90, CALM = 3, COOL = 5;
    const points = [[40, 30], [60, 50], [75, 80], [85, 100]];
    const X = (c) => 46 + c * 5.7, Y = (p) => 14 + (100 - p) * 2.5;
    const at = (celsius) => {
      const next = points.findIndex(([c]) => c > celsius);
      if (next === 0) return points[0][1];
      if (next < 0) return points.at(-1)[1];
      const [[c0, p0], [c1, p1]] = [points[next - 1], points[next]];
      return Math.round(p0 + (p1 - p0) * (celsius - c0) / (c1 - c0));
    };
    let celsius = 54, basis = 54, hot = false, turned = 0;
    const line = s("path", { class: "line" }), area = s("path", { class: "area" });
    const here = s("line", { class: "here", y1: Y(100), y2: Y(0) }), dot = s("circle", { class: "dot", r: 6 });
    const handles = points.map((_, n) => s("circle", { class: "handle", r: 11, tabindex: 0, role: "slider", "aria-label": `Point ${n + 1}. Arrow keys move it.`, "aria-valuemin": 0, "aria-valuemax": 100 }));
    const svg = s("svg", { class: "chart", viewBox: "0 0 640 300", role: "group", "aria-label": "Fan speed by temperature" },
      s("rect", { class: "hotzone", x: X(LIMIT), y: Y(100), width: X(100) - X(LIMIT), height: Y(0) - Y(100) }),
      s("rect", { class: "floor", x: X(0), y: Y(MINIMUM), width: X(100) - X(0), height: Y(0) - Y(MINIMUM) }),
      [0, 50, 100].map((p) => [s("line", { class: "grid", x1: X(0), x2: X(100), y1: Y(p), y2: Y(p) }), s("text", { class: "axis", x: 38, y: Y(p) + 4, "text-anchor": "end" }, `${p}%`)]).flat(),
      [0, 20, 40, 60, 80, 100].map((c) => s("text", { class: "axis", x: X(c), y: 288, "text-anchor": "middle" }, `${c} °C`)),
      s("text", { class: "axis", x: X(1), y: Y(MINIMUM) + 18 }, "below the minimum of 30%"),
      area, line, here, dot, handles);
    const fan = h("span", {});
    fan.innerHTML = `${FAN}${window.ICONS.fan}</svg>`;
    const speed = h("strong"), why = h("p", { "aria-live": "polite" });
    const draw = (spin) => {
      const all = [[0, points[0][1]], ...points, [100, points.at(-1)[1]]];
      const path = all.map(([c, p]) => `${X(c)} ${Y(p)}`).join("L");
      line.setAttribute("d", `M${path}`);
      area.setAttribute("d", `M${path}V${Y(0)}H${X(0)}Z`);
      handles.forEach((handle, n) => {
        handle.setAttribute("cx", X(points[n][0]));
        handle.setAttribute("cy", Y(points[n][1]));
        handle.setAttribute("aria-valuenow", points[n][1]);
        handle.setAttribute("aria-valuetext", `${points[n][1]}% at ${points[n][0]} °C`);
      });
      const asked = at(basis), percent = hot ? 100 : clamp(asked, MINIMUM, 100);
      here.setAttribute("x1", X(celsius));
      here.setAttribute("x2", X(celsius));
      dot.setAttribute("cx", X(basis));
      dot.setAttribute("cy", Y(percent));
      speed.textContent = `${percent}%`;
      why.textContent = hot ? `Full speed, because the processor reached 90 °C. The curve counts again below 85 °C.`
        : asked < MINIMUM ? "The curve asks for less, but the fan never runs slower than its minimum."
          : basis - celsius > 0.5 ? `It got a little cooler, but the fan waits for 3 °C before it slows down. So the speed still goes by ${basis} °C.`
            : `Between two points the speed follows the line, here at ${celsius} °C.`;
      if (spin) {
        turned += 120 + percent * 9;
        fan.firstChild.style.transform = `rotate(${turned}deg)`;
      }
    };
    const heat = slider("Processor", { min: 20, max: 100, value: celsius }, (value) => {
      celsius = value;
      if (celsius >= LIMIT) hot = true; else if (celsius < LIMIT - COOL) hot = false;
      basis = clamp(basis, celsius, celsius + CALM);
      draw(true);
      return `${value} °C`;
    });
    const move = (n, c, p) => {
      const low = points[n - 1] ?? [-1, 0], high = points[n + 1] ?? [101, 100];
      points[n] = [clamp(Math.round(c), low[0] + 1, high[0] - 1), clamp(Math.round(p), low[1], high[1])];
      draw(true);
    };
    handles.forEach((handle, n) => {
      let held = false;
      handle.addEventListener("pointerdown", (event) => { held = true; handle.setPointerCapture(event.pointerId); });
      handle.addEventListener("pointermove", (event) => {
        if (!held) return;
        const point = new DOMPoint(event.clientX, event.clientY).matrixTransform(svg.getScreenCTM().inverse());
        move(n, (point.x - 46) / 5.7, 100 - (point.y - 14) / 2.5);
      });
      for (const end of ["pointerup", "pointercancel"]) handle.addEventListener(end, () => { held = false; });
      handle.addEventListener("keydown", (event) => {
        const by = { ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, 1], ArrowDown: [0, -1] }[event.key];
        if (!by) return;
        event.preventDefault();
        move(n, points[n][0] + by[0], points[n][1] + by[1]);
      });
    });
    root.append(h("div", { class: "plot" }, svg), h("div", { class: "readout" }, fan, speed, why), h("div", { class: "controls" }, heat));
    draw(false);
  }

  // ---- What happens when something fails: the table in docs/protocols/fans.md

  // Seconds of the picture, its parts (until, who, words) and the events.
  const FAULTS = {
    silent: ["The agent stops", 45, [[34, "you", "Your curve"], [45, "bios", "The computer"]],
      [[4, "The agent sends its rules for the last time and is gone."], [14, "The helper still follows the curve by itself."], [34, "30 seconds of silence: the fan goes back to the computer."]]],
    hot: ["It gets too hot", 45, [[12, "you", "Your curve"], [32, "hot", "Full speed"], [45, "you", "Your curve"]],
      [[12, "The processor reaches 90 °C: full speed for every controlled fan."], [24, "88 °C is not cool enough yet."], [32, "Below 85 °C the curve counts again."]]],
    sensor: ["A temperature is lost", 90, [[16, "you", "Your curve"], [76, "bios", "The computer"], [90, "you", "Your curve"]],
      [[12, "The first reading fails. The fan keeps its speed."], [16, "Three in a row failed: the fan goes back to the computer."], [76, "A minute later the helper tries again, and the temperature is there."]]],
    still: ["The fan stands still", 45, [[16, "you", "Your curve"], [45, "bios", "The computer"]],
      [[12, "The fan turned before and now reports 0 rpm."], [16, "Three times in a row: the fan goes back to the computer."], [30, "It stays there until you choose again."]]],
    crash: ["The helper crashes", 45, [[14, "you", "Your curve"], [17, "stale", ""], [26, "bios", "The computer"], [45, "you", "Your curve"]],
      [[14, "The process is gone. For a moment the fan keeps its last speed."], [17, "Windows starts the helper again. First of all it gives back the fan that it had noted."], [26, "The agent repeats its rules, at most 10 seconds later, and your curve counts again."]]],
  };

  function faults(root) {
    const lane = h("div", { class: "lane" }), events = h("ul", { class: "events" });
    let turn = 0, chosen = "silent";
    const show = (name, play) => {
      const mine = ++turn;
      const [, length, parts, said] = FAULTS[name];
      let from = 0;
      const nodes = parts.map(([until, who, words]) => {
        const part = h("div", { class: `part ${who}`, style: `left:${from / length * 100}%;width:${(until - from) / length * 100}%` }, words);
        from = until;
        return part;
      });
      const times = said.map(([time]) => h("time", { style: `left:${time / length * 100}%` }, `${time} s`));
      const head = h("div", { class: "head-line" });
      lane.replaceChildren(...nodes, ...times.slice(0), head);
      const items = said.map(([time, text]) => h("li", {}, h("b", {}, `${time} s`), text));
      events.replaceChildren(...items);
      const at = (seconds) => {
        head.style.left = `${seconds / length * 100}%`;
        items.forEach((item, i) => item.classList.toggle("done", said[i][0] <= seconds));
      };
      if (calm.matches || !play) return at(length);
      const start = performance.now();
      const move = (now) => {
        const seconds = Math.min(length, (now - start) / 7000 * length);
        at(seconds);
        if (seconds < length && mine === turn) requestAnimationFrame(move);
      };
      requestAnimationFrame(move);
    };
    root.append(h("div", { class: "plot" }, h("div", { style: "min-width:440px" }, lane), events), h("div", { class: "controls" },
      options("What goes wrong", Object.entries(FAULTS).map(([id, [name]]) => [id, name]), chosen, (name) => { chosen = name; show(name, true); }),
      h("button", { type: "button", class: "button", onclick: () => show(chosen, true) }, "Play again")));
    show(chosen, false);
    let told = false;
    whenSeen(lane, (now) => { if (now && !told) { told = true; show(chosen, true); } });
  }

  // ---- Alerts: `check` in hub-agent/src/store.rs. The levels are made up.

  function alerts(root) {
    // Hours and percent of a mouse over a day.
    const samples = [[0, 46], [1, 44], [2, 41], [3, 39], [4, 36], [5, 33], [6, 31], [7, 28], [8, 26], [9, 23], [10, 21], [11, 19], [12, 17], [13, 15], [14, 13], [15, 11], [16, 9], [17, 8], [18, 22], [19, 45], [20, 68], [21, 90], [22, 100], [23, 98], [24, 96]];
    const PLUGGED = 17, X = (at) => 46 + at * 24, Y = (p) => 14 + (100 - p) * 2.3;
    const path = samples.map(([at, p]) => `${X(at)} ${Y(p)}`).join("L");
    const limit = s("line", { class: "limit", x1: X(0), x2: X(24) }), bells = s("g");
    const cursor = s("g", { opacity: 0 }, s("line", { class: "here", y1: Y(100), y2: Y(0) }), s("circle", { class: "dot", r: 5 }));
    const svg = s("svg", { class: "chart", viewBox: "0 0 640 280", role: "img", "aria-label": "The level of a mouse falls from 46% to 8% in 17 hours and rises to 100% on its cable." },
      [0, 50, 100].map((p) => [s("line", { class: "grid", x1: X(0), x2: X(24), y1: Y(p), y2: Y(p) }), s("text", { class: "axis", x: 38, y: Y(p) + 4, "text-anchor": "end" }, `${p}%`)]).flat(),
      ["08:00", "14:00", "20:00", "02:00", "08:00"].map((t, n) => s("text", { class: "axis", x: X(n * 6), y: 268, "text-anchor": "middle" }, t)),
      s("text", { class: "axis", x: X(PLUGGED) + 8, y: Y(4) }, "on the cable"),
      s("path", { class: "area", d: `M${path}V${Y(0)}H${X(0)}Z` }), s("path", { class: "line", d: `M${path}`, pathLength: 1 }), limit, bells, cursor);
    const says = h("p", { "aria-live": "polite" }), count = h("strong", { style: "min-width:0" });
    let percent = 20, once = true;
    const draw = () => {
      limit.setAttribute("y1", Y(percent));
      limit.setAttribute("y2", Y(percent));
      let last = null;
      const told = [];
      for (const [at, p] of samples.filter(([time]) => time <= PLUGGED)) {
        if (p <= percent && (last === null || (!once && p + 5 <= last))) { told.push([at, p]); last = p; }
      }
      bells.replaceChildren(...told.map(([at, p]) => s("g", { class: "bell" }, s("circle", { cx: X(at), cy: Y(p), r: 8 }))));
      count.textContent = told.length;
      says.textContent = told.length ? `${told.length === 1 ? "notification" : "notifications"}, at ${told.map(([, p]) => `${p}%`).join(", ")}. Charging starts a new count.`
        : "notifications. The level never gets this low.";
    };
    svg.addEventListener("pointermove", (event) => {
      const x = new DOMPoint(event.clientX, event.clientY).matrixTransform(svg.getScreenCTM().inverse()).x;
      const [at, p] = samples[clamp(Math.round((x - 46) / 24), 0, 24)];
      cursor.setAttribute("opacity", 1);
      cursor.firstChild.setAttribute("x1", X(at));
      cursor.firstChild.setAttribute("x2", X(at));
      cursor.lastChild.setAttribute("cx", X(at));
      cursor.lastChild.setAttribute("cy", Y(p));
      hover.textContent = `${String((8 + at) % 24).padStart(2, "0")}:00, ${p}%`;
    });
    svg.addEventListener("pointerleave", () => { cursor.setAttribute("opacity", 0); hover.textContent = ""; });
    const hover = h("span", { class: "quiet" });
    root.append(h("div", { class: "plot" }, svg), h("div", { class: "readout" }, count, says), h("div", { class: "controls" },
      slider("Alert at", { min: 5, max: 50, value: 20 }, (value) => { percent = value; draw(); return `${value}%`; }),
      options("How often", [[true, "Once per discharge"], [false, "Again at every 5% lost"]], true, (value) => { once = value; draw(); }), hover));
  }

  // ---- The checks of an update: `Release::read` in hub-update/src/lib.rs

  const CHECKS = [["Signature", "One of the keys inside the app signed exactly this manifest."],
    ["File name", "It is DeskHub-<version>-setup.exe, and nothing else."],
    ["Size", "Between 1 byte and 200 MB."],
    ["Version", "It is newer than the installed one."],
    ["Content", "The downloaded file has the size and the SHA-256 of the manifest."]];
  const TRICKS = [["none", "A real release", -1, "The installer starts, while its file is still locked."],
    ["manifest", "Someone changes the manifest", 0, "Nothing is downloaded. One changed byte is enough."],
    ["key", "Someone signs with another key", 0, "Nothing is downloaded. The app only trusts the keys that it was built with."],
    ["old", "An older release comes back", 3, "Nothing is downloaded. A copy never goes back to an older version."],
    ["file", "Someone swaps the installer", 4, "The download is thrown away and never started."]];

  function update(root) {
    const items = CHECKS.map(([name, text]) => h("li", {}, h("b", {}, name), h("span", {}, text)));
    const verdict = h("p", { class: "verdict", "aria-live": "polite" });
    let turn = 0;
    const run = async (trick) => {
      const mine = ++turn;
      const [, , stop, end] = TRICKS.find(([id]) => id === trick);
      items.forEach((item) => { item.className = ""; });
      verdict.textContent = "";
      for (const [at, item] of items.entries()) {
        await wait(420);
        if (mine !== turn) return;
        item.className = at === stop ? "bad" : "ok";
        if (at === stop) break;
      }
      verdict.textContent = end;
    };
    root.append(h("div", { class: "plot" }, h("ul", { class: "checks" }, items), verdict),
      h("div", { class: "controls" }, options("What the app finds", TRICKS.map(([id, name]) => [id, name]), "none", run)));
    let told = false;
    whenSeen(root, (now) => { if (now && !told) { told = true; run("none"); } });
  }

  // ---- The bus of the memory modules: `transfer_allowed` in hub-openrgb/shim/guard.h

  function bus(root) {
    const says = h("p", { "aria-live": "polite" }, "The colored addresses are closed for writing. Choose one to see why.");
    const why = (at) => at >= 0x30 && at <= 0x35 ? "Locks and unlocks the identification of a module. No write gets through."
      : at === 0x36 || at === 0x37 ? "Selects which half of the identification is read. Only that one command gets through."
        : at >= 0x50 && at <= 0x57 ? "Holds the size and timings of a module. A change can keep the computer from starting. Only the choice of a page to read, and an empty call that asks who is there, get through."
          : "Not part of the identification. The guard lets a controller of OpenRGB write here.";
    const cells = Array.from({ length: 128 }, (_, at) => {
      const name = at.toString(16).toUpperCase().padStart(2, "0");
      const shut = (at >= 0x30 && at <= 0x37) || (at >= 0x50 && at <= 0x57);
      const tell = () => { says.replaceChildren(h("b", {}, `0x${name}. `), why(at)); };
      return h("button", { type: "button", class: shut ? "shut" : null, "aria-label": `Address ${name}${shut ? ", closed" : ""}`, tabindex: shut ? 0 : -1, onclick: tell, onpointerenter: tell, onfocus: tell }, name);
    });
    root.append(h("div", { class: "plot" }, h("div", { class: "bus" }, cells)), h("div", { class: "readout" }, says));
  }

  // ---- A message: `send` in hub-ipc/src/lib.rs

  function wire(root) {
    const version = Number(root.dataset.ipcVersion);
    const requests = [["status", "Status", "Status"], ["wait", "Wait for a change", { Snapshot: { after: 41 } }],
      ["light", "Light a device", { SetLighting: { id: "3151:4015", lighting: { effect: "Wave", color: [255, 122, 26], brightness: 100, speed: 40, direction: "Right" } } }],
      ["fan", "Fix a fan at 60%", { SetFan: { id: "nct6796d-r:5", mode: { Fixed: 60 } } }]];
    const bytes = h("div", { class: "bytes", "aria-label": "The first bytes of the message" });
    const json = h("pre", { "data-plain": true, style: "margin:14px 0 0" });
    const show = (id) => {
      const text = JSON.stringify({ version, body: requests.find(([name]) => name === id)[2] });
      const body = new TextEncoder().encode(text), size = new Uint8Array(4);
      new DataView(size.buffer).setUint32(0, body.length, true);
      const cell = (byte, kind) => h("span", { class: kind }, byte.toString(16).padStart(2, "0"));
      bytes.replaceChildren(...[...size].map((b) => cell(b, "len")), ...[...body.slice(0, 20)].map((b) => cell(b)), h("span", {}, `and ${Math.max(0, body.length - 20)} more`));
      json.textContent = text;
    };
    root.append(h("div", { class: "plot" }, bytes, json), h("div", { class: "controls" }, options("Message", requests.map(([id, name]) => [id, name]), "status", show)));
    show("status");
  }

  // ---- The look of the window, which the site can wear too

  function looks(root) {
    const level = (name, percent, kind = "") => h("div", {}, h("span", {}, name), h("span", { class: `level ${kind}`, style: `--w:${percent}%` }, h("b")), h("span", {}, `${percent}%`));
    const keyboard = h("div", {}, "", h("span", {}, "82%"));
    keyboard.insertAdjacentHTML("afterbegin", drawing("keyboard"));
    const panel = h("div", { class: "mini mini-panel", role: "img", "aria-label": "Panel: a sidebar, a notice about a low battery and a list of devices" },
      h("aside", {}, [100, 70, 85, 60, 75].map((w) => h("i", { style: `width:${w}%` }))),
      h("section", {}, h("div", { class: "mini-alert" }, "Charge the mouse"), h("div", { class: "mini-list" }, level("Mouse", 12, "low"), level("Keyboard", 82), level("Headset", 64, "charging"))));
    const stage = h("div", { class: "mini mini-stage", role: "img", "aria-label": "Stage: one keyboard fills the window, with its level of 82%" },
      h("span", {}, "K86"), keyboard, h("div", { class: "mini-film" }, [1, 2, 3, 4, 5].map(() => h("i"))));
    const PALETTES = [["", "Graphite", "#2B2E33", "#FF8A78"], ["cobalt", "Cobalt", "#2F4BE0", "#FFB98F"], ["plum", "Plum", "#812663", "#FFB394"], ["moss", "Moss", "#46641A", "#C5B2FF"]];
    const dots = PALETTES.map(([id, name, left, right]) => h("button", { type: "button", onclick: () => setLook("palette", id) },
      h("i", { style: `background:linear-gradient(90deg,${left} 50%,${right} 50%)` }), name));
    const show = () => dots.forEach((dot, at) => dot.setAttribute("aria-pressed", String((document.documentElement.dataset.palette ?? "") === PALETTES[at][0])));
    document.addEventListener("look", show);
    show();
    root.append(h("div", { class: "plot" }, h("div", { class: "looks" }, panel, stage)), h("div", { class: "controls" }, h("div", { class: "dots", role: "group", "aria-label": "Colors" }, dots)));
  }

  const DEMOS = { desk, processes, curve, faults, alerts, update, bus, wire, looks };
  for (const root of document.querySelectorAll("[data-demo]")) {
    const caption = root.querySelector("figcaption");
    DEMOS[root.dataset.demo](root);
    if (caption) root.append(caption);
  }
  for (const node of document.querySelectorAll("[data-seen]")) {
    const watch = new IntersectionObserver(([entry]) => {
      if (entry.isIntersecting) { node.classList.add("seen"); watch.disconnect(); }
    }, { threshold: 0.3 });
    watch.observe(node);
  }
})();
