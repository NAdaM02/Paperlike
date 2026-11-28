import { describe, expect, it } from "vitest";
import { podcastChipName } from "./podcast";

describe("podcastChipName", () => {
  it("uses the overview's title with the downloaded file's extension", () => {
    expect(podcastChipName("How Engineering Mechanics Defies Gravity", "audio-overview.m4a")).toBe("How Engineering Mechanics Defies Gravity.m4a");
    expect(podcastChipName("Trusses", "x.WAV")).toBe("Trusses.wav");
  });

  it("does not double an extension the title already has", () => {
    expect(podcastChipName("Trusses.mp3", "x.m4a")).toBe("Trusses.m4a");
  });

  it("falls back to m4a and to a plain title", () => {
    expect(podcastChipName("Trusses", "download")).toBe("Trusses.m4a");
    expect(podcastChipName("  ", "x.m4a")).toBe("Audio overview.m4a");
  });
});
