// The observatory's only script, served by it. It adds to what the page
// already says, and nothing it adds is the only way to read a value:
// - a chart shows what a bucket holds (each bucket's <title>) by pointer,
//   touch or the arrow keys, with a line across, and a legend of several
//   series hides or shows each;
// - a table.sortable sorts by a column header marked data-sort.
// Without this script the browser shows the same words on hover and the
// table is in its given order.
"use strict";

const clamp = (n, lo, hi) => Math.min(Math.max(n, lo), hi);

document.querySelectorAll("figure.chart").forEach((figure) => {
  const svg = figure.querySelector("svg");
  const cross = figure.querySelector("line.cross");
  const plot = figure.querySelector(".plot");
  const rects = Array.from(figure.querySelectorAll("rect.hit"));
  if (!svg || !cross || !plot || rects.length === 0) return;
  const name = svg.getAttribute("aria-label") || "Chart";

  const tip = document.createElement("div");
  tip.className = "tip";
  tip.hidden = true;
  tip.setAttribute("role", "status");
  plot.appendChild(tip);

  // The words move from each <title> to the tip, so that the browser's
  // own tooltip does not show them twice.
  rects.forEach((rect) => {
    const title = rect.querySelector("title");
    if (!title) return;
    rect.dataset.tip = title.textContent;
    title.remove();
  });

  plot.tabIndex = 0;
  plot.setAttribute("role", "group");
  plot.setAttribute("aria-label", `${name}. Left and right arrow keys inspect, Escape closes.`);
  svg.style.touchAction = "pan-y";

  let current = -1;

  const dismiss = () => {
    if (current >= 0) rects[current].classList.remove("active");
    current = -1;
    figure.classList.remove("on");
    tip.hidden = true;
  };

  const show = (i) => {
    const rect = rects[i];
    if (!rect) return;
    if (current >= 0) rects[current].classList.remove("active");
    current = i;
    rect.classList.add("active");
    const x = Number(rect.getAttribute("x")) + Number(rect.getAttribute("width")) / 2;
    cross.setAttribute("x1", x);
    cross.setAttribute("x2", x);
    figure.classList.add("on");
    tip.textContent = rect.dataset.tip || "";
    tip.hidden = false;
    const box = svg.getBoundingClientRect();
    const width = Number(svg.viewBox.baseVal.width) || box.width;
    const at = box.left - plot.getBoundingClientRect().left + (x / width) * box.width;
    tip.style.left = `${clamp(at - tip.offsetWidth / 2, 0, plot.clientWidth - tip.offsetWidth)}px`;
  };

  const under = (event) => {
    const box = svg.getBoundingClientRect();
    if (box.width <= 0) return -1;
    const share = (event.clientX - box.left) / box.width;
    return clamp(Math.floor(share * rects.length), 0, rects.length - 1);
  };

  svg.addEventListener("pointerdown", (event) => show(under(event)));
  svg.addEventListener("pointermove", (event) => {
    if (event.pointerType === "mouse" || event.buttons) show(under(event));
  });
  svg.addEventListener("pointerleave", (event) => {
    if (event.pointerType === "mouse") dismiss();
  });
  document.addEventListener("pointerdown", (event) => {
    if (!figure.contains(event.target)) dismiss();
  });

  plot.addEventListener("keydown", (event) => {
    const last = rects.length - 1;
    let next;
    switch (event.key) {
      case "ArrowLeft":
      case "ArrowUp":
        next = current < 0 ? last : Math.max(current - 1, 0);
        break;
      case "ArrowRight":
      case "ArrowDown":
        next = current < 0 ? 0 : Math.min(current + 1, last);
        break;
      case "Home":
        next = 0;
        break;
      case "End":
        next = last;
        break;
      case "Escape":
        dismiss();
        return;
      default:
        return;
    }
    event.preventDefault();
    show(next);
  });
  plot.addEventListener("blur", dismiss);

  // Each series of a chart of several can be hidden, so that another is
  // read on its own: its parts carry data-series, as its legend item does.
  const items = Array.from(figure.querySelectorAll("ul.legend > li[data-series]"));
  if (items.length < 2) return;
  items.forEach((item) => {
    const index = item.dataset.series;
    const label = item.textContent.replace(/\s+/g, " ").trim();
    const button = document.createElement("button");
    button.type = "button";
    button.className = "legend-toggle";
    while (item.firstChild) button.appendChild(item.firstChild);
    item.appendChild(button);
    const set = (shown) => {
      button.setAttribute("aria-pressed", String(shown));
      button.title = `${shown ? "Hide" : "Show"} ${label}`;
      item.classList.toggle("off", !shown);
      svg.querySelectorAll(`[data-series="${index}"]`).forEach((part) => {
        part.style.display = shown ? "" : "none";
        part.classList.toggle("off", !shown);
      });
    };
    set(true);
    button.addEventListener("click", () => {
      set(button.getAttribute("aria-pressed") !== "true");
    });
  });
});

// A table.sortable sorts by a header marked data-sort ("text" or
// "number"), on a cell's data-value or else its words; a cell with no
// value is last whichever way, and equal ones keep their given order.
document.querySelectorAll("table.sortable").forEach((table) => {
  const heads = Array.from(table.querySelectorAll("thead th[data-sort]"));
  const empty = (value) => value === "" || value === null;
  const valueOf = (cell, kind) => {
    if (!cell) return null;
    const raw = cell.hasAttribute("data-value") ? cell.dataset.value : cell.textContent;
    const text = raw.trim();
    if (kind !== "number") return text === "" ? null : text;
    const n = Number.parseFloat(text.replace(/,/g, ""));
    return Number.isFinite(n) ? n : null;
  };

  heads.forEach((th) => {
    const kind = th.dataset.sort === "number" ? "number" : "text";
    const button = document.createElement("button");
    button.type = "button";
    button.className = "sort";
    while (th.firstChild) button.appendChild(th.firstChild);
    const arrow = document.createElement("span");
    arrow.className = "sort-arrow";
    arrow.setAttribute("aria-hidden", "true");
    arrow.textContent = "\u2195";
    button.appendChild(arrow);
    th.appendChild(button);
    th.setAttribute("aria-sort", "none");

    button.addEventListener("click", () => {
      const descending = th.getAttribute("aria-sort") === "ascending";
      heads.forEach((other) => {
        other.setAttribute("aria-sort", "none");
        other.querySelector(".sort-arrow").textContent = "\u2195";
      });
      th.setAttribute("aria-sort", descending ? "descending" : "ascending");
      arrow.textContent = descending ? "\u25BC" : "\u25B2";
      const column = th.cellIndex;
      const sign = descending ? -1 : 1;
      table.querySelectorAll("tbody").forEach((body) => {
        const rows = Array.from(body.rows).map((row, order) => ({
          row,
          order,
          value: valueOf(row.cells[column], kind),
        }));
        rows.sort((a, b) => {
          if (empty(a.value) || empty(b.value)) {
            if (empty(a.value) && empty(b.value)) return a.order - b.order;
            return empty(a.value) ? 1 : -1;
          }
          const order =
            kind === "number"
              ? a.value - b.value
              : a.value.localeCompare(b.value, undefined, { numeric: true, sensitivity: "base" });
          return order * sign || a.order - b.order;
        });
        rows.forEach(({ row }) => body.appendChild(row));
      });
    });
  });
});
