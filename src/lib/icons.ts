export interface IconPart {
  d: string;
  fill?: boolean;
  evenodd?: boolean;
  /** Drawn in `--icon-on` instead of the text colour: a mark on a filled shape (a ticked box's tick). */
  tone?: "on";
}

export interface IconDef {
  box: number;
  parts: IconPart[];
}

// Drawn on an 11 px grid (centre 5.5): 1 px strokes on half pixels land on whole pixels at 100 %.
const circle = (cx: number, cy: number, r: number) =>
  `M${cx - r} ${cy}a${r} ${r} 0 1 0 ${2 * r} 0a${r} ${r} 0 1 0 ${-2 * r} 0Z`;
const rect = (x: number, y: number, w: number, h: number) => `M${x} ${y}h${w}v${h}h${-w}Z`;

const line = (d: string): IconPart => ({ d });
const solid = (d: string, evenodd = false): IconPart => ({ d, fill: true, evenodd });
const icon = (...parts: IconPart[]): IconDef => ({ box: 11, parts });

const STAR = "M5.5 0.7L6.79 4.12L10.45 4.29L7.59 6.58L8.56 10.11L5.5 8.1L2.44 10.11L3.41 6.58L0.55 4.29L4.21 4.12Z";
const TAG = "M1.5 1.5H5.25L9.5 5.75L5.75 9.5L1.5 5.25Z";
const SPEAKER = "M0.5 4H2.5L5.5 1.5V9.5L2.5 7H0.5Z";
const FOLDER = "M1.5 2.5H4.5L5.5 3.5H9.5V8.5H1.5Z";
const BOX = "M2 0.5H9A1.5 1.5 0 0 1 10.5 2V9A1.5 1.5 0 0 1 9 10.5H2A1.5 1.5 0 0 1 0.5 9V2A1.5 1.5 0 0 1 2 0.5Z";
const BOX_FILL = "M2 0H9A2 2 0 0 1 11 2V9A2 2 0 0 1 9 11H2A2 2 0 0 1 0 9V2A2 2 0 0 1 2 0Z";

function gearTeeth(): string {
  let d = "";
  for (let i = 0; i < 8; i++) {
    const a = (i * Math.PI) / 4;
    const [cos, sin] = [Math.cos(a), Math.sin(a)];
    const pts = [
      [5, 0.6],
      [7, 0.6],
      [7, 3.2],
      [5, 3.2],
    ].map(([x, y]) => [6 + (x - 6) * cos - (y - 6) * sin, 6 + (x - 6) * sin + (y - 6) * cos]);
    d += `M${pts.map(([x, y]) => `${x.toFixed(2)} ${y.toFixed(2)}`).join("L")}Z`;
  }
  return d;
}

export const ICONS = {
  close: icon(line("M2.5 2.5L8.5 8.5M8.5 2.5L2.5 8.5")),
  add: icon(line("M5.5 1.5V9.5M1.5 5.5H9.5")),
  remove: icon(line("M1.5 5.5H9.5")),
  // Window caption buttons at Windows 11's size: 10 px, the dash on the upper of the two centre rows.
  minimize: { box: 10, parts: [line("M0 4.5H10")] },
  maximize: { box: 10, parts: [line("M1.5 0.5H8.5A1 1 0 0 1 9.5 1.5V8.5A1 1 0 0 1 8.5 9.5H1.5A1 1 0 0 1 0.5 8.5V1.5A1 1 0 0 1 1.5 0.5Z")] },
  restore: {
    box: 10,
    parts: [
      line("M1.5 2.5H6.5A1 1 0 0 1 7.5 3.5V8.5A1 1 0 0 1 6.5 9.5H1.5A1 1 0 0 1 0.5 8.5V3.5A1 1 0 0 1 1.5 2.5Z"),
      line("M2.5 2.5V1.5A1 1 0 0 1 3.5 0.5H8.5A1 1 0 0 1 9.5 1.5V6.5A1 1 0 0 1 8.5 7.5H7.5"),
    ],
  },
  closeWindow: { box: 10, parts: [line("M0.35 0.35L9.65 9.65M9.65 0.35L0.35 9.65")] },
  caret: icon(solid("M2 4H9L5.5 7Z")),
  chevronRight: icon(line("M3.5 1.5L7.5 5.5L3.5 9.5")),
  chevronDown: icon(line("M1.5 3.5L5.5 7.5L9.5 3.5")),
  folder: icon(line(FOLDER)),
  folderOpen: icon(line("M1.5 8.5V2.5H4.5L5.5 3.5H8.5V5.5M1.5 8.5L3 5.5H9.5L8 8.5Z")),
  file: icon(line("M2.5 1.5H6.5L8.5 3.5V9.5H2.5Z")),
  search: icon(line(circle(4.5, 4.5, 3)), line("M6.8 6.8L9.5 9.5")),
  palette: icon(line("M1.5 2.5L4.5 5.5L1.5 8.5M5.5 8.5H9.5")),
  external: icon(line("M4 2.5H8.5V7M8.5 2.5L2.5 8.5")),
  more: icon(solid(circle(2, 5.5, 1) + circle(5.5, 5.5, 1) + circle(9, 5.5, 1))),
  grip: icon(solid([3, 6].flatMap((x) => [1, 4.5, 8].map((y) => rect(x, y, 2, 2))).join(""))),
  gear: {
    box: 12,
    parts: [solid(circle(6, 6, 3.9) + circle(6, 6, 1.6), true), solid(gearTeeth())],
  },
  // Two sliders with ring knobs (docs/lab/gear.html S4, Max 2026-12-11).
  settings: icon(line("M1 3H5.5M9.5 3H10M1 8H1.5M5.5 8H10"), line(circle(7.5, 3, 2)), line(circle(3.5, 8, 2))),
  check: icon(line("M1.5 5.75L4.2 8.45L9.5 2.55")),
  warning: icon(solid("M5.5 0.8L10.6 10H0.4Z" + rect(5, 4, 1, 3) + rect(5, 8, 1, 1), true)),
  dot: icon(solid(circle(5.5, 5.5, 2.5))),
  cloud: icon(line("M3 8.5H8.5A2 2 0 0 0 8.7 4.5A3 3 0 0 0 3 4A2.25 2.25 0 0 0 3 8.5Z")),
  pull: icon(line("M5.5 1.5V7.5M3 5L5.5 7.5L8 5M1.5 9.5H9.5")),
  push: icon(line("M5.5 7.5V1.5M3 4L5.5 1.5L8 4M1.5 9.5H9.5")),
  undo: icon(line("M2.5 4.5H6.5A2 2 0 0 1 6.5 8.5H3.5M4.5 2.5L2.5 4.5L4.5 6.5")),
  redo: icon(line("M8.5 4.5H4.5A2 2 0 0 0 4.5 8.5H7.5M6.5 2.5L8.5 4.5L6.5 6.5")),
  branch: icon(line("M2.5 1V10"), line(circle(7, 3, 1.5)), line("M7 4.5C7 7 2.5 6.5 2.5 9")),
  repo: icon(line("M1.5 8.5V2.5A1 1 0 0 1 2.5 1.5H9.5V7.5H2.5A1 1 0 0 0 2.5 9.5H9.5M4.5 4H7.5")),
  openTab: icon(line("M1.5 5.5H7.5M5 3L7.5 5.5L5 8M9.5 1.5V9.5")),
  merge: icon(line("M2.5 1.5V3.5L5.5 6.5V9.5M8.5 1.5V3.5L5.5 6.5")),
  commit: icon(line(circle(5.5, 5.5, 2)), line("M0.5 5.5H3.5M7.5 5.5H10.5")),
  rebase: icon(line("M1.5 5.5A4 4 0 1 0 2.67 2.67M2.4 0.8V2.9H4.5")),
  refresh: icon(line("M9.5 5.5A4 4 0 1 1 8.33 2.67M8.6 0.8V2.9H6.5")),
  stackChild: icon(line("M3.5 0.5V10.5M3.5 5.5H8.5")),
  swap: icon(line("M1.5 3.5H9.5M7.5 1.5L9.5 3.5L7.5 5.5M9.5 7.5H1.5M3.5 5.5L1.5 7.5L3.5 9.5")),
  edit: icon(line("M1.5 9.5L2 7L7.5 1.5L9.5 3.5L4 9ZM6.5 2.5L8.5 4.5")),
  worktree: icon(line("M1.5 3.5H7.5V9.5H1.5ZM3.5 3.5V1.5H9.5V7.5H7.5")),
  tag: icon(solid(TAG + circle(3.5, 3.5, 1), true)),
  tagOutline: icon(line(TAG), solid(circle(3.6, 3.6, 0.9))),
  stash: icon(line("M1.5 1.5H9.5V3.5H1.5ZM2.5 3.5V9.5H8.5V3.5M4.5 5.5H6.5")),
  sparkle: icon(solid("M5.5 0.5C6 4 7 5 10.5 5.5C7 6 6 7 5.5 10.5C5 7 4 6 0.5 5.5C4 5 5 4 5.5 0.5Z")),
  list: icon(line("M1.5 2.5H9.5M1.5 5.5H9.5M1.5 8.5H9.5")),
  tree: icon(line("M1.5 2.5H9.5M1.5 4.5V8.5M4.5 5.5H9.5M4.5 8.5H9.5")),
  ticks: icon(line(rect(1.5, 1.5, 8, 8)), line("M3.3 5.6L4.8 7.1L7.7 4")),
  // A tick box's three states.
  boxOff: icon(line(BOX)),
  boxOn: icon(solid(BOX_FILL), { ...line("M3 5.5L4.8 7.3L8 3.7"), tone: "on" }),
  boxPart: icon(line(BOX), solid(rect(3, 5, 5, 1))),
  sidebar: icon(line(rect(0.5, 1.5, 10, 8)), line("M3.5 1.5V9.5")),
  clock: icon(line(circle(5.5, 5.5, 4)), line("M5.5 3V5.5H7.5")),
  star: icon(solid(STAR)),
  starOutline: icon(line(STAR)),
  play: icon(solid("M3 1.5V9.5L9.5 5.5Z")),
  pause: icon(solid(rect(2.5, 1.5, 2, 8) + rect(6.5, 1.5, 2, 8))),
  stepBack: icon(solid("M9.5 2V9L4 5.5Z" + rect(1.5, 2, 1.5, 7))),
  stepForward: icon(solid("M1.5 2V9L7 5.5Z" + rect(8, 2, 1.5, 7))),
  volume: icon(solid(SPEAKER), line("M7.5 3.8A2.5 2.5 0 0 1 7.5 7.2M8.8 2.2A4.6 4.6 0 0 1 8.8 8.8")),
  mute: icon(solid(SPEAKER), line("M7.5 4L10 6.5M10 4L7.5 6.5")),
  expand: icon(line("M6.5 1.5H9.5V4.5M9.5 1.5L6.5 4.5M4.5 9.5H1.5V6.5M1.5 9.5L4.5 6.5")),
  swipe: icon(line("M1 5.5H10M3 3.5L1 5.5L3 7.5M8 3.5L10 5.5L8 7.5")),
  kEnter: icon(line("M8.5 2.5V6.5H2.5M4.5 4.5L2.5 6.5L4.5 8.5")),
  kBackspace: icon(line("M3.5 2.5H10.5V8.5H3.5L0.5 5.5ZM5.5 4L8.5 7M8.5 4L5.5 7")),
  kUp: icon(line("M5.5 9.5V1.5M2.5 4.5L5.5 1.5L8.5 4.5")),
  kDown: icon(line("M5.5 1.5V9.5M2.5 6.5L5.5 9.5L8.5 6.5")),
  kLeft: icon(line("M9.5 5.5H1.5M4.5 2.5L1.5 5.5L4.5 8.5")),
  kRight: icon(line("M1.5 5.5H9.5M6.5 2.5L9.5 5.5L6.5 8.5")),
  kUpDown: icon(line("M3.5 9V2M1.5 4L3.5 2L5.5 4M7.5 2V9M5.5 7L7.5 9L9.5 7")),
} satisfies Record<string, IconDef>;

export type IconName = keyof typeof ICONS;

const GLYPHS: [string, IconName][] = [
  ["⚠", "warning"],
  ["↑↓", "kUpDown"],
  ["↵", "kEnter"],
  ["⌫", "kBackspace"],
  ["↑", "kUp"],
  ["↓", "kDown"],
  ["←", "kLeft"],
  ["→", "kRight"],
];

export type GlyphPiece = { text: string } | { icon: IconName };

/** Splits text that comes as data ("Ctrl+↵", "↑1 ↓2", "⚠ conflict") into text and icons. */
export function glyphPieces(text: string): GlyphPiece[] {
  const pieces: GlyphPiece[] = [];
  let rest = "";
  for (let i = 0; i < text.length; ) {
    const hit = GLYPHS.find(([glyph]) => text.startsWith(glyph, i));
    if (!hit) {
      rest += text[i++];
      continue;
    }
    if (rest) {
      pieces.push({ text: rest });
      rest = "";
    }
    pieces.push({ icon: hit[1] });
    i += hit[0].length;
  }
  if (rest) {
    pieces.push({ text: rest });
  }
  return pieces;
}
