/**
 * The prompts Study tools send, in one place. Each one is a short general instruction plus what
 * Paperlike knows (course, what you are looking at, what you typed, who you are, your language),
 * so the model chooses the form of the answer. Nothing about the student is written in here.
 */

const ABOUT_KEY = "pl.study.about";
const LANGS_KEY = "pl.study.languages";
const LANG_KEY = "pl.study.language";

/** One free line, e.g. "First-semester aerospace engineering; I like intuition before formulas." */
export function aboutMe(): string {
  return (localStorage.getItem(ABOUT_KEY) || "").trim();
}
export function setAboutMe(text: string) {
  localStorage.setItem(ABOUT_KEY, text.trim());
}

/** The languages you use, first is the default. Empty means: answer in the language of the question. */
export function languages(): string[] {
  return (localStorage.getItem(LANGS_KEY) || "")
    .split(",")
    .map((l) => l.trim())
    .filter(Boolean);
}
export function setLanguages(text: string) {
  localStorage.setItem(LANGS_KEY, text);
}

/** The language answers come in now: your last pick if it is still in your set, else the first. */
export function currentLanguage(): string | null {
  const set = languages();
  const saved = localStorage.getItem(LANG_KEY);
  return saved && set.includes(saved) ? saved : set[0] ?? null;
}
export function setCurrentLanguage(lang: string) {
  localStorage.setItem(LANG_KEY, lang);
}

/** Fixed prompts (Ask presets, Analyze) with the student's About me and answer language at the end. */
export function withProfile(prompt: string): string {
  const about = aboutMe();
  const lang = currentLanguage();
  const tail = [about ? `About the student: ${about}` : "", lang ? `Answer in ${lang}.` : ""].filter(Boolean).join("\n");
  return tail ? `${prompt}\n\n${tail}` : prompt;
}

export type StudyIntent = "explain" | "method" | "practice" | "podcast";

export type StudyContext = {
  course?: string;
  /** What the student is looking at: the text of the selection, or a note title. */
  looking?: string;
  /** What they typed, e.g. "I lose track after the support reactions". */
  words?: string;
  language?: string | null;
};

const INTENT: Record<StudyIntent, string> = {
  explain: "They want to understand this.",
  method:
    "They want to learn the method behind it. Say when it applies, give the steps as a short numbered checklist, point out the usual traps and, if a worked solution is shown, map its lines onto the steps.",
  practice: "Give them a similar problem with different numbers to solve by hand, and do not give the answer yet.",
  podcast:
    "They want a spoken overview for review. Choose the angle from the course and what they are looking at. Keep it intuitive; skip long derivations.",
};

/** The one study prompt. The intent adds a line; the model decides the rest of the shape. */
export function studyPrompt(intent: StudyIntent, ctx: StudyContext): string {
  const lang = ctx.language ?? currentLanguage();
  const about = aboutMe();
  return [
    `You are helping a student with their course${ctx.course ? ` "${ctx.course}"` : ""}. Use the course sources and their notation and conventions, and say where things come from.`,
    about ? `About the student: ${about}` : "",
    ctx.looking ? `They are looking at:\n${ctx.looking}` : "",
    ctx.words ? `In their words: ${ctx.words}` : "",
    INTENT[intent],
    "Work out what would help most right now and answer in that form. If the goal is unclear, ask one short question first.",
    lang ? `Answer in ${lang}.` : "",
  ]
    .filter(Boolean)
    .join("\n\n");
}
