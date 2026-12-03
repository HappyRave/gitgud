const MONTHS = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

/** Short relative age as the graph shows it: "now", "5 min", "3 h", "23 Oct", "23 Oct 2024". */
export function age(seconds: number, now = Date.now() / 1000): string {
  const diff = now - seconds;
  if (diff < 60) {
    return "now";
  }
  if (diff < 3600) {
    return `${Math.floor(diff / 60)} min`;
  }
  if (diff < 86400) {
    return `${Math.floor(diff / 3600)} h`;
  }
  const d = new Date(seconds * 1000);
  const day = `${d.getDate()} ${MONTHS[d.getMonth()]}`;
  return d.getFullYear() === new Date(now * 1000).getFullYear() ? day : `${day} ${d.getFullYear()}`;
}

/** The age in at most three characters, for a narrow history: "now", "5m", "3h", "4d", "6w", "2y". */
export function tinyAge(seconds: number, now = Date.now() / 1000): string {
  const diff = now - seconds;
  const steps: [number, string][] = [
    [365 * 86400, "y"],
    [7 * 86400, "w"],
    [86400, "d"],
    [3600, "h"],
    [60, "m"],
  ];
  for (const [size, unit] of steps) {
    if (diff >= size) {
      return `${Math.floor(diff / size)}${unit}`;
    }
  }
  return "now";
}

const shortDates = new Intl.DateTimeFormat(undefined, { month: "short", day: "numeric", year: "2-digit" });

/** A short local date ("Oct 23, 24"), "" for none; one formatter for every row. */
export function shortDate(seconds: number): string {
  return seconds ? shortDates.format(seconds * 1000) : "";
}

/** Local "HH:MM". */
export function clock(seconds: number): string {
  const d = new Date(seconds * 1000);
  return `${String(d.getHours()).padStart(2, "0")}:${String(d.getMinutes()).padStart(2, "0")}`;
}

/** Local "YYYY-MM-DD HH:MM", for tooltips. */
export function fullDate(seconds: number): string {
  const d = new Date(seconds * 1000);
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${clock(seconds)}`;
}
