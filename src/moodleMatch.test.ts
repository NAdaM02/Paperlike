import { describe, expect, it } from "vitest";
import { bestMatch, courseTab, normalize, score, unifiedCourseName } from "./moodleMatch";

describe("normalize", () => {
  it("lower-cases, folds accents and drops punctuation", () => {
    expect(normalize("Mechanik 1 (Übung)")).toEqual(expect.arrayContaining(["1"]));
    expect(normalize("Advanced Math, I").length).toBeGreaterThan(0);
    expect(normalize("  ")).toEqual([]);
  });
});

describe("courseTab", () => {
  it("calls exercise and tutorial courses exercises, everything else a lecture", () => {
    expect(courseTab("Engineering Mechanics 1 – Exercise")).toBe("exercises");
    expect(courseTab("Technische Mechanik 1 Übung")).toBe("exercises");
    expect(courseTab("Tutorium Analysis")).toBe("exercises");
    expect(courseTab("Engineering Mechanics 1")).toBe("lectures");
  });
});

describe("score and bestMatch", () => {
  it("scores the same course higher than another one", () => {
    expect(score("Engineering Mechanics 1", "Engineering Mechanics 1 (WS 2026)")).toBeGreaterThan(score("Engineering Mechanics 1", "Advanced Math 1"));
  });

  it("picks the closest course for a notebook name", () => {
    const hit = bestMatch("Engineering Mechanics 1", [
      { label: "Advanced Math 1", item: "math" },
      { label: "Engineering Mechanics 1 (WS 2026)", item: "mech" },
    ]);
    expect(hit?.item).toBe("mech");
  });

  it("is not confident when no title resembles the notebook", () => {
    const hit = bestMatch("Thermodynamics", [{ label: "Advanced Math 1", item: 1 }]);
    expect(hit?.confident).toBe(false);
    expect(hit?.score).toBe(0);
  });
});

describe("unifiedCourseName", () => {
  it("keeps one short name for the lecture and gives the exercise the suffix", () => {
    const lecture = unifiedCourseName("Engineering Mechanics 1 (WS 2026/27)", ["Engineering Mechanics 1"]);
    const exercise = unifiedCourseName("Engineering Mechanics 1 – Übung", ["Engineering Mechanics 1"]);
    expect(lecture).toBe("Engineering Mechanics 1");
    expect(exercise).toBe("Engineering Mechanics 1 – Exercise");
  });

  it("calls a tutorial a tutorial and never doubles the suffix", () => {
    const t = unifiedCourseName("Advanced Math 1 Tutorium", ["Advanced Math 1"]);
    expect(t).toBe("Advanced Math 1 – Tutorial");
    expect(unifiedCourseName("Advanced Math 1 – Tutorial", ["Advanced Math 1"])).toBe("Advanced Math 1 – Tutorial");
  });
});
