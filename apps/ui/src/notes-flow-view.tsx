// The notes of a line of the history, drawn as Android draws them (Flow.kt
// `NotesFlow`): a line saying how many in and out, and under it the bars,
// spent on the left, made on the right by whom they went to, a curve from each
// to the middle. No identifiers: only how large each note is and where it went.
// Under way, the notes not made yet show faint, as one bar for their part.
// Amounts have three decimals always, smaller. A Lightning payment done goes
// to its provider, and a dotted line continues to the invoice paid and the fee kept.

import { BAR, HEAD, INDENT, LABEL, ROW, WIDTH, barLength, decimalRuns, fit, fixed, flowOf, inAndOut, notesTo, onwardLines, onwardOf, sizeOf, spentHeading, type Flow, type PaidTo } from "./notes-flow";
import type { Activity, NotesOf } from "./types";

const AMBER = "#C98A2B";

/** A bar's colour by whom it went to; spent, none. */
const colorOf = (to: PaidTo | null): string => (to === "hub" ? AMBER : to === "kept" ? "var(--secondary)" : "var(--primary)");

/** `text` with the three decimals of its amounts smaller (Flow.kt `smallDecimals`). */
const said = (text: string) => decimalRuns(text).map((run, i) => (run.small ? <tspan key={i} font-size="0.8em">{run.text}</tspan> : run.text));

/** A curve from `a` to `b`, leaving and arriving level. */
const curve = (ax: number, ay: number, bx: number, by: number): string => {
  const mid = (ax + bx) / 2;
  return `M${ax} ${ay} C${mid} ${ay} ${mid} ${by} ${bx} ${by}`;
};

export function NotesFlow(props: { activity: Activity; notes: NotesOf }) {
  const flow = flowOf(props.notes);
  if (!flow) return null;
  return <Drawing activity={props.activity} flow={flow} />;
}

function Drawing(props: { activity: Activity; flow: Flow }) {
  const { activity, flow } = props;
  const pending = activity.state === "pending";
  const onward = onwardOf(activity, flow);
  const { height, left, right, most } = sizeOf(flow, onward);
  const onwardRows = onward ? onwardLines(onward) : [];
  const shown = flow.out.map((b) => ({ b, notes: b.notes.length ? b.notes : [b.amount] }));
  const leftEdge = WIDTH * 0.36;
  const rightEdge = WIDTH * 0.56;
  const longest = Math.min(leftEdge, WIDTH - rightEdge) - LABEL;
  const middle = { x: (leftEdge + rightEdge) / 2, y: height / 2 };
  const onwardSaid = onwardRows.map(([name, amount]) => `${name}: ${fixed(amount)}.`).join(" ");
  const described = `Spent ${flow.spent.map(fixed).join(", ") || "none"}. ${shown.map(({ b, notes }) => `${notesTo(activity.kind, b.to)}: ${notes.map(fixed).join(", ")}.${b.to === "payee" && onwardSaid ? ` Then ${onwardSaid}` : ""}`).join(" ")}`;
  const text = 15;
  const spentColor = "var(--on-var)";

  const parts: preact.JSX.Element[] = [];
  // Spent: bars ending at the column's edge, amounts outside.
  let y = (height - (HEAD + ROW * left)) / 2;
  parts.push(
    <text key="sh" x={0} y={y + text} class="flow-label" style={{ fill: spentColor }}>
      {said(fit(spentHeading(flow, activity.kind), leftEdge))}
    </text>,
  );
  y += HEAD;
  const ends: { x: number; y: number }[] = [];
  if (flow.spent.length === 0) ends.push({ x: leftEdge, y: y + ROW / 2 });
  flow.spent.forEach((amount, i) => {
    const len = barLength(amount, most, longest);
    parts.push(<rect key={`s${i}`} x={leftEdge - len} y={y + (ROW - BAR) / 2} width={len} height={BAR} rx={4} style={{ fill: spentColor }} opacity={0.8} />);
    parts.push(
      <text key={`st${i}`} x={leftEdge - len - 4} y={y + text} text-anchor="end" class="flow-label" style={{ fill: spentColor }}>
        {said(fit(fixed(amount), leftEdge - len - 4))}
      </text>,
    );
    ends.push({ x: leftEdge, y: y + ROW / 2 });
    y += ROW;
  });
  const curves = ends.map((e, i) => <path key={`cs${i}`} d={curve(e.x, e.y, middle.x, middle.y)} fill="none" style={{ stroke: spentColor }} stroke-width={1.5} opacity={0.45} />);

  // Made, by whom: a heading, then bars from the column's edge, amounts outside.
  y = (height - (HEAD * shown.length + ROW * (right + onwardRows.length))) / 2;
  shown.forEach(({ b, notes }, g) => {
    const color = colorOf(b.to);
    parts.push(
      <text key={`h${g}`} x={rightEdge} y={y + text} class="flow-label" style={{ fill: color }}>
        {said(fit(`${notesTo(activity.kind, b.to)} · ${fixed(b.amount)} sat`, WIDTH - rightEdge))}
      </text>,
    );
    y += HEAD;
    const faint = pending && b.notes.length === 0 && b.to !== "hub";
    notes.forEach((amount, i) => {
      const len = barLength(amount, most, longest);
      curves.push(<path key={`c${g}-${i}`} d={curve(middle.x, middle.y, rightEdge, y + ROW / 2)} fill="none" style={{ stroke: color }} stroke-width={1.5} opacity={faint ? 0.25 : 0.55} />);
      parts.push(<rect key={`b${g}-${i}`} x={rightEdge} y={y + (ROW - BAR) / 2} width={len} height={BAR} rx={4} style={{ fill: color }} opacity={faint ? 0.35 : 1} />);
      parts.push(
        <text key={`t${g}-${i}`} x={rightEdge + len + 4} y={y + text} class="flow-label" style={{ fill: color }}>
          {said(fit(fixed(amount), WIDTH - rightEdge - len - 4))}
        </text>,
      );
      y += ROW;
    });
    if (b.to === "payee" && onwardRows.length) {
      // The provider passes it on: a dotted line from its note down to the invoice paid and the fee it kept.
      const stem = rightEdge + 6;
      const last = y + ROW * (onwardRows.length - 0.5);
      curves.push(<path key="od" d={`M${stem} ${y - (ROW - BAR) / 2} V${last}`} fill="none" style={{ stroke: color }} stroke-width={1.5} stroke-dasharray="2 3" opacity={0.7} />);
      onwardRows.forEach(([name, amount], i) => {
        const tone = name === "Invoice" ? color : AMBER;
        const mid = y + ROW / 2;
        curves.push(<path key={`ot${i}`} d={`M${stem} ${mid} H${rightEdge + INDENT}`} fill="none" style={{ stroke: tone }} stroke-width={1.5} stroke-dasharray="2 3" opacity={0.7} />);
        parts.push(<circle key={`oc${i}`} cx={rightEdge + INDENT + 3} cy={mid} r={3} style={{ fill: tone }} />);
        parts.push(
          <text key={`ox${i}`} x={rightEdge + INDENT + 8} y={y + text} class="flow-label" style={{ fill: tone }}>
            {said(fit(`${name} · ${fixed(amount)}`, WIDTH - rightEdge - INDENT - 8))}
          </text>,
        );
        y += ROW;
      });
    }
  });
  return (
    <div class="notes-flow">
      <p class="flow-says" data-testid="notes-in-out">
        {inAndOut(flow)}
      </p>
      <svg class="flow-art" viewBox={`0 0 ${WIDTH} ${height}`} role="img" aria-label={described} data-testid="notes-flow">
        {curves}
        {parts}
        <circle cx={middle.x} cy={middle.y} r={3} style={{ fill: spentColor }} />
      </svg>
    </div>
  );
}
