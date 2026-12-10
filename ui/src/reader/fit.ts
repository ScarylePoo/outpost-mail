// Fitting a formatted message to the reading pane.
//
// Mail is laid out for a fixed width, usually 600 pixels of nested tables,
// and its own rules for narrow screens were in the style sheet that
// render.rs threw away. The fitting is done here instead, in three steps,
// each used only if the one before was not enough:
//
// 1. Nothing may insist on a width (FIT_STYLE).
// 2. A table that is still wider than the pane stops being a table: its
//    cells become blocks and stack, one under the other. Tables of a single
//    column go first. They are only wrappers that hold a width, and nothing
//    looks different without them, but what is inside them is then free to
//    narrow. Only when none of those is left do tables with real columns
//    go, the outermost first, and then the wrappers inside them again. A
//    table that fits (a number beside its footnote, a button) is left as
//    its sender drew it.
// 3. Whatever is still too wide is shown smaller, the whole message
//    together. With the tables gone this is rare.

const STACK = "outpost-stack";
const GONE = "outpost-gone";

/** Goes into the message's frame. */
export const FIT_STYLE = `
  html { overflow: hidden; }
  body { box-sizing: border-box; transform-origin: 0 0; }
  table, tbody, tr, td, th, div, p, center, img, pre, blockquote, h1, h2, h3, ul, ol {
    max-width: 100% !important; min-width: 0 !important;
  }
  img { height: auto; }
  table.${STACK},
  table.${STACK} > tbody, table.${STACK} > thead, table.${STACK} > tfoot,
  table.${STACK} > * > tr,
  table.${STACK} > * > tr > td, table.${STACK} > * > tr > th {
    display: block !important; width: auto !important; height: auto !important;
    box-sizing: border-box; float: none !important;
  }
  html body .${GONE}.${GONE} { display: none !important; }
`;

/** A cell that only kept two columns apart: nothing to show once they stack. */
function isGutter(cell: HTMLTableCellElement): boolean {
  return !cell.querySelector("img, table, a, hr") && !(cell.textContent ?? "").replace(/[\s\u00a0\u200b\u200c\u200d\ufeff\u034f\u00ad]/g, "");
}

const hidden = (e: Element) => e.ownerDocument.defaultView?.getComputedStyle(e).display === "none";

/** The cells of a row that the sender meant to be seen. */
const shownCells = (row: HTMLTableRowElement) => [...row.cells].filter((c) => !hidden(c));

const oneColumn = (table: HTMLTableElement) => [...table.rows].every((row) => shownCells(row).length < 2);

function stack(table: HTMLTableElement) {
  // Mail hides its alternative layouts (one for phones, one for desks) with
  // "display: none". Becoming a block must not bring those back.
  const parts = [...table.children, ...table.rows, ...[...table.rows].flatMap((row) => [...row.cells])];
  const gone = parts.filter(hidden);
  for (const row of table.rows) {
    const cells = shownCells(row);
    if (cells.length > 1) gone.push(...cells.filter(isGutter));
  }
  table.classList.add(STACK);
  for (const e of gone) e.classList.add(GONE);
}

/**
 * Makes the message in `doc` fit the width of its frame. Returns how tall
 * the message now is. Safe to call again whenever the frame's width or the
 * message's content changes: it starts from the message as it was sent.
 */
export function fitMessage(doc: Document): number {
  const root = doc.documentElement;
  const body = doc.body;
  body.style.width = "";
  body.style.transform = "";
  for (const e of doc.querySelectorAll(`.${STACK}, .${GONE}`)) e.classList.remove(STACK, GONE);

  const room = root.clientWidth;
  const wide = () => Math.max(root.scrollWidth, body.scrollWidth);
  if (room > 0) {
    // Each pass frees one level of nesting; mail nests deeply.
    for (let pass = 0; pass < 60 && wide() > room + 1; pass++) {
      const over = [...doc.querySelectorAll<HTMLTableElement>(`table:not(.${STACK})`)].filter(
        (t) => !hidden(t) && t.getBoundingClientRect().width > room + 1,
      );
      if (over.length === 0) break;
      const wrappers = over.filter(oneColumn);
      const next = wrappers.length > 0 ? wrappers : over.filter((t) => !over.some((o) => o !== t && o.contains(t)));
      next.forEach(stack);
    }
    const left = wide();
    if (left > room + 1) {
      body.style.width = `${left}px`;
      body.style.transform = `scale(${room / left})`;
    }
  }
  // Measured from the content, not the page: a page is never shorter than
  // its window, so the frame would never get shorter again.
  return Math.ceil(body.getBoundingClientRect().bottom);
}
