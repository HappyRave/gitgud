const MONTHS = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
const WEEKDAYS = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];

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
  return d.getFullYear() === new Date(now * 1000).getFullYear() ? day(d) : `${day(d)} ${d.getFullYear()}`;
}

const day = (d: Date) => `${d.getDate()} ${MONTHS[d.getMonth()]}`;

/** The local day: "Today", "Yesterday", "Fri 11 Dec", "Thu 11 Dec 2025". */
export function dayName(seconds: number, now = Date.now() / 1000): string {
  const d = new Date(seconds * 1000);
  const today = new Date(now * 1000);
  // Midday to midday: a day with a clock change isn't 24 h long.
  const ago = Math.round((today.setHours(12, 0, 0, 0) - new Date(d).setHours(12, 0, 0, 0)) / 86_400_000);
  if (ago === 0 || ago === 1) {
    return ago ? "Yesterday" : "Today";
  }
  const named = `${WEEKDAYS[d.getDay()]} ${day(d)}`;
  return d.getFullYear() === today.getFullYear() ? named : `${named} ${d.getFullYear()}`;
}

/** A moment in a log: "17:52" today, else with its day, "Yesterday 17:52". */
export function dayClock(seconds: number, now = Date.now() / 1000): string {
  const on = dayName(seconds, now);
  return on === "Today" ? clock(seconds) : `${on} ${clock(seconds)}`;
}

/** The whole date where there's room for it, in the ages' style: "23 Oct 2024, 15:16". */
export function longDate(seconds: number): string {
  const d = new Date(seconds * 1000);
  return `${day(d)} ${d.getFullYear()}, ${clock(seconds)}`;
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
