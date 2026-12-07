import type { Point } from "./motion";

export type RailRow = { lane?: 0 | 1; wip?: boolean };
export type RailPath = { d: string; lane: number; dashed: boolean };
export type RailDot = { x: number; y: number; lane: number; wip: boolean; head: boolean };

export const LANE_X = [30, 50];

const path = ([x1, y1]: Point, [x2, y2]: Point) => {
  if (x1 === x2) {
    return `M${x1} ${y1} L${x2} ${y2}`;
  }
  const my = (y1 + y2) / 2;
  return `M${x1} ${y1} C${x1} ${my} ${x2} ${my} ${x2} ${y2}`;
};

/**
 * The commit graph of a list of rows: one main lane, a row on lane 1 forks off the row above and
 * merges into the row below, a WIP row is joined to the next by a dashed line.
 */
export function rail(rows: RailRow[], at: Point[], head: number) {
  const paths: RailPath[] = [];
  for (let i = 0; i < rows.length - 1; i++) {
    const here = rows[i], next = rows[i + 1];
    if (here.wip) {
      paths.push({ d: path(at[i], at[i + 1]), lane: 0, dashed: true });
    } else if (next.lane === 1) {
      paths.push({ d: path(at[i], at[i + 1]), lane: 1, dashed: false });
      if (i + 2 < rows.length) {
        paths.push({ d: path(at[i], at[i + 2]), lane: 0, dashed: false });
      }
    } else if (here.lane === 1) {
      paths.push({ d: path(at[i], at[i + 1]), lane: 1, dashed: false });
    } else {
      paths.push({ d: path(at[i], at[i + 1]), lane: 0, dashed: false });
    }
  }
  const dots: RailDot[] = rows.map((r, i) => ({ x: at[i][0], y: at[i][1], lane: r.lane ?? 0, wip: !!r.wip, head: i === head }));
  return { paths, dots };
}
