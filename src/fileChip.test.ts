import { describe, expect, it } from "vitest";
import { AUDIO_CHIP_H, AUDIO_CHIP_W, audioMaxHeight, audioMetrics, fileChipBox, isAudioName } from "./fileChip";

describe("audio chips", () => {
  it("knows an audio file by its extension", () => {
    for (const n of ["a.mp3", "b.M4A", "c.wav", "d.ogg", "e.aac", "f.flac", "g.opus"]) expect(isAudioName(n)).toBe(true);
    expect(isAudioName("notes.pdf")).toBe(false);
  });

  it("caps the height at half the width, never below 28", () => {
    expect(audioMaxHeight(280)).toBe(140);
    expect(audioMaxHeight(100)).toBe(50);
    expect(audioMaxHeight(40)).toBe(28);
  });

  it("shows a chip that was saved too tall at the cap, and leaves other files alone", () => {
    expect(fileChipBox({ name: "x.m4a", width: 280, height: 400 })).toEqual({ w: 280, h: 140 });
    expect(fileChipBox({ name: "x.m4a", width: 280, height: 72 })).toEqual({ w: 280, h: 72 });
    expect(fileChipBox({ name: "data.zip", width: 200, height: 52 })).toEqual({ w: 200, h: 52 });
  });

  it("scales everything with the card and never below a readable floor", () => {
    const base = audioMetrics(AUDIO_CHIP_W, AUDIO_CHIP_H);
    const small = audioMetrics(100, 28);
    const big = audioMetrics(560, 144);
    expect(small.font).toBeLessThan(base.font);
    expect(big.font).toBeGreaterThan(base.font);
    expect(small.play).toBeLessThan(base.play);
    expect(small.font).toBeGreaterThanOrEqual(5);
    expect(small.play).toBeGreaterThanOrEqual(9);
    // The smaller side decides, so a wide flat card does not get a huge play button.
    expect(audioMetrics(560, AUDIO_CHIP_H).play).toBe(base.play);
  });
});
