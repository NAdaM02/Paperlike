import { describe, expect, it } from "vitest";
import { relativeDay } from "./relativeDate";

// Wednesday 2026-11-25, midday: the week started on Monday the 23rd.
const now = new Date(2026, 10, 25, 12, 0, 0);
const at = (y: number, m: number, d: number) => new Date(y, m - 1, d, 8, 0, 0);

describe("relativeDay", () => {
  it("says Today and Yesterday", () => {
    expect(relativeDay(at(2026, 11, 25), now)).toBe("Today");
    expect(relativeDay(at(2026, 11, 24), now)).toBe("Yesterday");
  });

  it("names the weekday earlier this week and Last week for the one before", () => {
    // Monday the 23rd is two days back and in the same week.
    expect(relativeDay(at(2026, 11, 23), now)).toBe("Monday");
    expect(relativeDay(at(2026, 11, 18), now)).toBe("Last week");
  });

  it("counts weeks, then says the month, then the year", () => {
    expect(relativeDay(at(2026, 11, 9), now)).toBe("2 weeks ago");
    expect(relativeDay(at(2026, 10, 12), now)).toBe("Last month");
    expect(relativeDay(at(2026, 3, 3), now)).toBe("March");
    expect(relativeDay(at(2025, 6, 1), now)).toBe("Last year");
    expect(relativeDay(at(2023, 6, 1), now)).toBe("3 years ago");
  });

  it("gives nothing for a future or invalid date", () => {
    expect(relativeDay(at(2026, 12, 25), now)).toBe("");
    expect(relativeDay("not a date", now)).toBe("");
  });
});
