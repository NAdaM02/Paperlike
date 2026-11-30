import { describe, expect, it } from "vitest";
import { markdownBlocks } from "./mdBlocks";

const runs = (md: string) => markdownBlocks(md).map((b) => (b as { runs: { text: string; b?: boolean; i?: boolean; math?: boolean; size: number }[] }).runs);

describe("markdownBlocks", () => {
  it("makes headings bold and larger than body text", () => {
    const [h1, h2, body] = runs("# Big\n## Smaller\nText");
    expect(h1[0]).toMatchObject({ text: "Big", b: true, size: 18 });
    expect(h2[0]).toMatchObject({ text: "Smaller", b: true, size: 14 });
    expect(body[0]).toMatchObject({ text: "Text", size: 12 });
  });

  it("turns - and * lines into bullets and keeps numbered steps numbered", () => {
    const blocks = markdownBlocks("- one\n* two\n1. first\n2) second");
    expect(blocks.map((b) => (b as { bullet: string | null }).bullet)).toEqual(["disc", "disc", null, null]);
    const text = runs("1. first\n2) second").map((r) => r[0].text);
    expect(text).toEqual(["1. first", "2. second"]);
  });

  it("reads LaTeX in $…$, $$…$$, \\(…\\) and \\[…\\] as math runs", () => {
    const [a] = runs("so $x^2$ and \\(y\\) then $$z=1$$ or \\[w\\]");
    const math = a.filter((r) => r.math).map((r) => r.text);
    expect(math).toEqual(["x^2", "y", "z=1", "w"]);
    expect(a.filter((r) => !r.math).map((r) => r.text).join("")).toBe("so  and  then  or ");
  });

  it("reads **bold** and *italic* and leaves a lone star alone", () => {
    const [a] = runs("a **b** c *d* e * f");
    expect(a.find((r) => r.text === "b")?.b).toBe(true);
    expect(a.find((r) => r.text === "d")?.i).toBe(true);
    expect(a.map((r) => r.text).join("")).toBe("a b c d e * f");
  });

  it("skips empty lines and gives an empty answer no blocks", () => {
    expect(markdownBlocks("\n\n  \n")).toEqual([]);
    expect(markdownBlocks("one\n\ntwo")).toHaveLength(2);
  });
});
