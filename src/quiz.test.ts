import { describe, expect, it } from "vitest";
import { parseCards } from "./quiz";

describe("parseCards", () => {
  it("reads the marked block the prompt asks for", () => {
    const text = `Here you go.
<<<PAPERLIKE_CARDS>>>
{"cards":[{"id":1,"topic":"Beams","question":"What is M at the free end?","answer":"Zero"}]}
<<<END>>>`;
    const cards = parseCards(text);
    expect(cards).toHaveLength(1);
    expect(cards[0]).toMatchObject({ topic: "Beams", question: "What is M at the free end?", answer: "Zero" });
  });

  it("reads a fenced json block and the short keys q and a", () => {
    const cards = parseCards('```json\n{"cards":[{"q":"One?","a":"1"},{"q":"Two?","a":"2"}]}\n```');
    expect(cards.map((c) => [c.question, c.answer])).toEqual([["One?", "1"], ["Two?", "2"]]);
    expect(cards.map((c) => c.id)).toEqual(["1", "2"]);
  });

  it("finds a bare object that holds cards inside other text", () => {
    const cards = parseCards('Sure! {"cards":[{"question":"Why?","answer":"Because."}]} Enjoy.');
    expect(cards).toHaveLength(1);
  });

  it("tolerates curly quotes and raw line breaks inside strings", () => {
    const cards = parseCards('{“cards”:[{“question”:“Line one\nline two?”,“answer”:“Yes”}]}');
    expect(cards).toHaveLength(1);
    expect(cards[0].answer).toBe("Yes");
  });

  it("drops cards without a question or an answer, and gives nothing for no cards", () => {
    expect(parseCards('{"cards":[{"question":"Only a question"},{"answer":"Only an answer"}]}')).toEqual([]);
    expect(parseCards("no json at all")).toEqual([]);
    expect(parseCards('{"cards":"not a list"}')).toEqual([]);
  });
});
