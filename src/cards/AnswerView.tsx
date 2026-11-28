import { memo, useMemo, useState } from "react";
import { AnalyzeIcon, analyzeLabel, promptAction } from "../Analyze";
import { summaryHtml } from "../brief";
import { IcChevron } from "../icons";
import type { QuickTurn } from "../QuickAsk";

type Turn = QuickTurn;

/* How an answer card shows the conversation: the question, the model's reasoning, the answer. Moved out of QuickAsk.tsx unchanged. */

/** The step the model is on: the first line of its reasoning (Claude's status line). */
export function thinkingStep(text: string): string {
  const line = text.split("\n", 1)[0].trim();
  return line.length > 90 ? `${line.slice(0, 89)}…` : line;
}

/** Reasoning as read from the page, one line per paragraph, with Markdown and LaTeX. */
export const ThoughtsText = memo(function ThoughtsText({ text, live, className }: { text: string; live?: boolean; className: string }) {
  const html = useMemo(() => summaryHtml(text.split("\n").join("\n\n"), { throttleMath: live }), [text, live]);
  return <div className={`${className} md-read`} dangerouslySetInnerHTML={{ __html: html }} />;
});

/** The model's reasoning, folded above its answer like the chat sites do; click to read it. */
export const ThoughtProcess = memo(function ThoughtProcess({ text }: { text: string }) {
  const [open, setOpen] = useState(false);
  return (
    <div className={`qa-thought ${open ? "open" : ""}`}>
      <button type="button" className="qa-thought-head" aria-expanded={open} onClick={() => setOpen((v) => !v)}>
        Thought process
        <IcChevron size={10} />
      </button>
      {open && <ThoughtsText text={text} className="qa-thought-text" />}
    </div>
  );
});

const UserTurnItem = memo(function UserTurnItem({ turn }: { turn: Turn }) {
  const act = useMemo(() => promptAction(turn.text), [turn.text]);
  const [open, setOpen] = useState(false);

  if (!act) {
    return (
      <div className="qa-q">
        {turn.images && turn.images.length > 0 && (
          <div className="qa-turn-images">
            {turn.images.map((img, idx) => (
              <img key={idx} src={img} alt="Attached" className="qa-turn-thumb" />
            ))}
          </div>
        )}
        {turn.text ? <div>{turn.text}</div> : null}
      </div>
    );
  }

  return (
    <button
      type="button"
      className={`qa-q qa-q-act ${open ? "open" : ""}`}
      aria-expanded={open}
      title={open ? "Hide the prompt" : "Show the full prompt"}
      onClick={() => setOpen((v) => !v)}
    >
      <span className="qa-q-act-head">
        <AnalyzeIcon action={act.action} size={12} />
        <b>{act.rescan ? `${analyzeLabel(act.action)} again` : analyzeLabel(act.action)}</b>
        <IcChevron size={10} />
      </span>
      {open && <span className="qa-q-act-text">{turn.text}</span>}
    </button>
  );
});

const ModelTurnItem = memo(function ModelTurnItem({
  text,
  thinking,
}: {
  text: string;
  thinking?: string;
}) {
  const html = useMemo(() => summaryHtml(text), [text]);
  return (
    <div className="qa-turn-a">
      {thinking && <ThoughtProcess text={thinking} />}
      <div className="qa-a md-read" dangerouslySetInnerHTML={{ __html: html }} />
    </div>
  );
});

export const TurnItem = memo(function TurnItem({ turn }: { turn: Turn }) {
  if (turn.role === "user") {
    return <UserTurnItem turn={turn} />;
  }
  return <ModelTurnItem text={turn.text} thinking={turn.thinking} />;
});

export const StreamingAnswer = memo(function StreamingAnswer({
  live,
  thinking,
  name,
}: {
  live: string;
  thinking?: string;
  name: string;
}) {
  const html = useMemo(() => summaryHtml(live, { throttleMath: true }), [live]);
  return (
    <>
      {thinking && <ThoughtProcess text={thinking} />}
      <div className="qa-a md-read live" dangerouslySetInnerHTML={{ __html: html }} />
      <span className="qa-typing" aria-label={`${name} is writing`}>
        <span />
        <span />
        <span />
      </span>
    </>
  );
});

