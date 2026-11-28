import { beforeEach, describe, expect, it } from "vitest";

// The prompts keep the student's profile in localStorage; Node has none.
const store = new Map<string, string>();
(globalThis as unknown as { localStorage: Storage }).localStorage = {
  getItem: (k: string) => store.get(k) ?? null,
  setItem: (k: string, v: string) => void store.set(k, String(v)),
  removeItem: (k: string) => void store.delete(k),
  clear: () => store.clear(),
  key: () => null,
  length: 0,
} as Storage;

import { currentLanguage, languages, setAboutMe, setCurrentLanguage, setLanguages, studyPrompt, withProfile } from "./prompts";

beforeEach(() => store.clear());

describe("languages", () => {
  it("is empty until set, then the first is the default", () => {
    expect(languages()).toEqual([]);
    expect(currentLanguage()).toBeNull();
    setLanguages("English, Hungarian , ");
    expect(languages()).toEqual(["English", "Hungarian"]);
    expect(currentLanguage()).toBe("English");
  });

  it("remembers a pick only while it is still in the set", () => {
    setLanguages("English, Hungarian");
    setCurrentLanguage("Hungarian");
    expect(currentLanguage()).toBe("Hungarian");
    setLanguages("English, Greek");
    expect(currentLanguage()).toBe("English");
  });
});

describe("studyPrompt", () => {
  it("names the course, the selection and the student's words, and adds the intent line", () => {
    const p = studyPrompt("method", { course: "Mechanics 1", looking: "Cut the beam at x", words: "I lose track after the reactions", language: "Hungarian" });
    expect(p).toContain('"Mechanics 1"');
    expect(p).toContain("Cut the beam at x");
    expect(p).toContain("I lose track after the reactions");
    expect(p).toContain("numbered checklist");
    expect(p.trim().endsWith("Answer in Hungarian.")).toBe(true);
  });

  it("leaves out what is not there", () => {
    const p = studyPrompt("explain", {});
    expect(p).not.toContain("They are looking at");
    expect(p).not.toContain("In their words");
    expect(p).not.toContain("About the student");
    expect(p).not.toContain("Answer in");
  });

  it("puts About me in when set", () => {
    setAboutMe("  First-semester aerospace  ");
    expect(studyPrompt("explain", {})).toContain("About the student: First-semester aerospace");
  });
});

describe("withProfile", () => {
  it("is the prompt itself with no profile, and keeps the prompt first with one", () => {
    expect(withProfile("Explain this.")).toBe("Explain this.");
    setAboutMe("Likes intuition");
    setLanguages("Hungarian");
    const p = withProfile("Explain this.");
    expect(p.startsWith("Explain this.")).toBe(true);
    expect(p).toContain("About the student: Likes intuition");
    expect(p.endsWith("Answer in Hungarian.")).toBe(true);
  });
});
