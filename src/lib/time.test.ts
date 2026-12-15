import { describe, expect, it } from "vitest";
import { age, clock, dayClock, dayName, fullDate, longDate, tinyAge } from "./time";

const at = (y: number, m: number, d: number, h = 12, min = 0) => new Date(y, m - 1, d, h, min).getTime() / 1000;

describe("age", () => {
  const now = at(2026, 11, 22, 12);

  it("counts minutes and hours for today's work", () => {
    expect(age(now - 20, now)).toBe("now");
    expect(age(now - 5 * 60, now)).toBe("5 min");
    expect(age(now - 3 * 3600 - 59, now)).toBe("3 h");
  });

  it("gives a day and month this year, and the year before that", () => {
    expect(age(at(2026, 10, 23), now)).toBe("23 Oct");
    expect(age(at(2024, 2, 1), now)).toBe("1 Feb 2024");
  });

  it("treats future times (clock skew) as now", () => {
    expect(age(now + 500, now)).toBe("now");
  });
});

describe("dayName and dayClock", () => {
  const now = at(2026, 12, 15, 0, 30);

  it("go by the calendar day, not by 24 hours", () => {
    expect(dayName(at(2026, 12, 15, 0, 1), now)).toBe("Today");
    expect(dayName(at(2026, 12, 14, 23, 59), now)).toBe("Yesterday");
    expect(dayName(at(2026, 12, 14, 0, 5), now)).toBe("Yesterday");
    expect(dayName(at(2026, 12, 11), now)).toBe("Fri 11 Dec");
    expect(dayName(at(2025, 12, 11), now)).toBe("Thu 11 Dec 2025");
  });

  it("leave today out of a moment's name", () => {
    expect(dayClock(at(2026, 12, 15, 0, 1), now)).toBe("00:01");
    expect(dayClock(at(2026, 12, 14, 17, 52), now)).toBe("Yesterday 17:52");
  });
});

describe("clock, longDate and fullDate", () => {
  it("pad to two digits", () => {
    expect(clock(at(2026, 1, 2, 3, 4))).toBe("03:04");
    expect(longDate(at(2026, 1, 2, 3, 4))).toBe("2 Jan 2026, 03:04");
    expect(fullDate(at(2026, 1, 2, 3, 4))).toBe("2026-01-02 03:04");
  });
});

describe("tinyAge", () => {
  const now = 1_000_000_000;
  it("names the largest whole unit in three characters at most", () => {
    expect(tinyAge(now - 30, now)).toBe("now");
    expect(tinyAge(now - 5 * 60, now)).toBe("5m");
    expect(tinyAge(now - 3 * 3600, now)).toBe("3h");
    expect(tinyAge(now - 4 * 86400, now)).toBe("4d");
    expect(tinyAge(now - 20 * 86400, now)).toBe("2w");
    expect(tinyAge(now - 800 * 86400, now)).toBe("2y");
  });
});
