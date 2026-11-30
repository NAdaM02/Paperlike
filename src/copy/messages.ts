import { IS_MAC, keyLabel } from "../platform";

/** The system file manager, by name. */
const FILES_APP = IS_MAC ? "Finder" : "File Explorer";
/** Every sentence a person sees in the tour, license card, feedback, and settings.
 *  Rewrite these in your own voice. The components only read this file. */

const FILE_ERRORS: Record<string, string> = {
  "file-missing": "That file isn't there anymore.",
  "file-folder": "Folders can't be added. Add the files inside it.",
  "file-too-large": "Files over 100 MB can't be added to a note.",
  "file-unreadable": `${IS_MAC ? "macOS" : "Windows"} didn't let Paperlike read that file. It may be open in another app.`,
  "file-open-failed": "Couldn't open the file.",
  "file-save-failed": "Couldn't save the file there.",
};

export const messages = {
  fileOpen: "Open",
  joinImages: "Join images",
  separateImages: "Separate images",
  analyzeHint: "Drag to select an area · Scroll or right-drag to move the note · Esc to cancel",
  quickWaiting: "Waiting for the other answer to finish",
  quickPinned: "Pinned to the note beside its area. Moving or resizing the card frees it.",
  fileSaveAs: "Save as…",
  fileSaved: "Saved.",
  fileMissing: "This file isn't in the note anymore.",
  fileShownNotRun: `Programs and scripts don't run from a note. It's selected in ${FILES_APP} instead.`,
  fileOpenNoteFirst: "Open a note to add files.",
  fileInsertHint: "Add any file. Double-click it on the page to open it.",
  fileInsertTitle: "Add files to this note",
  fileDropHint: "Drop to add to this note",
  fileError: (code: string) => FILE_ERRORS[code] ?? "Something went wrong with that file.",
  fileReadError: (name: string, code: string) => `${name}: ${FILE_ERRORS[code] ?? "couldn't be read."}`,
  whatsappUrl: "https://wa.me/qr/NCPPW4YCTTZ4K1",

  trialDays: (n: number) => (n === 1 ? "1 day left" : `${n} days left`),
  trialHome: (n: number) => (n === 1 ? "1 day left of trial" : `${n} days left of trial`),
  trialInfo: "You can still view and export notes after trial ends.",
  trialNotice:
    "5 days remaining until your first month of Paperlike. Enjoying Paperlike? Consider buying a license.",
  premiumOff: "Ask and Moodle stay off after the trial. You can still view and export notes.",
  priceDefault: "",
  trialEnded: "Trial ended",
  expiredCorner: "Expired",
  readOnly:
    "\nTo get a key, simply send me a quick message on WhatsApp\n\"hi! I'm looking for a paperlike key. I'd like to go with Revolut/ cash/ bank transfer/...\" ",
  expiredBanner:
    "The trial is over. You can still read and export notes. Drawing, typing, and other features stay off until a key is activated.",
  activate: "Activate",
  keyPlaceholder: "Paste your key",
  whatsappHint: "Arrange a key on WhatsApp",

  settingsTitle: "Settings",
  settingsTabGeneral: "General",
  settingsTabDrawing: "Drawing",
  settingsTabControls: "Controls",
  controlsOverview: "Overview",
  controlsCustomize: "Customize",
  controlsOverviewHint: "Everything you can press, as it's set up now. Nothing changes here.",
  controlsCustomizeHint:
    "Click + Add, then press a key, a combination or an extra mouse button. Buttons that Logi Options+ maps to a keystroke work too.",
  settingsTabFiles: "Files",
  settingsFiles: "Note files",
  settingsTabAbout: "About",
  settingsTabLicense: "License",
  licenseCorner: (secs: number) => {
    const left = Math.max(0, Math.floor(secs));
    const piece = (n: number, one: string, many: string) => (n === 1 ? `1 ${one}` : `${n} ${many}`);
    if (left >= 86_400) {
      const days = Math.floor(left / 86_400);
      const months = Math.floor(days / 30);
      if (months >= 2) return `License activated. ${months} months remaining.`;
      return `License activated. ${piece(days, "day", "days")} remaining.`;
    }
    const hours = Math.floor(left / 3600);
    const minutes = Math.floor((left % 3600) / 60);
    const seconds = left % 60;
    if (left >= 3 * 3600) return `License activated. ${piece(hours, "hour", "hours")} remaining.`;
    if (left >= 10 * 60) {
      const parts = hours > 0 ? [piece(hours, "hour", "hours")] : [];
      parts.push(piece(minutes, "minute", "minutes"));
      return `License activated. ${parts.join(" ")} remaining.`;
    }
    const parts = minutes > 0 ? [piece(minutes, "minute", "minutes")] : [];
    parts.push(piece(seconds, "second", "seconds"));
    return `License activated. ${parts.join(" ")} remaining.`;
  },
  licensePermanent: "Permanently licensed.",
  settingsAppearance: "Appearance",
  settingsTheme: "Theme",
  settingsThemeBright: "Bright",
  settingsThemeMix: "Mix",
  settingsThemeMixHint: "Dark interface, bright page.",
  settingsThemeDark: "Dark",
  settingsApp: "On this computer",
  settingsAboutApp: "Paperlike",
  settingsVersion: (v: string) => `Version ${v}`,
  settingsVersionLoading: "Version…",
  settingsLicense: "Your key",
  settingsDanger: "Uninstall",
  updateInstalledTitle: "Paperlike just got better.",
  updateInstalledVersion: (v: string) => `Welcome to new version ${v}.`,
  updateHistoryTitle: "Update notes",
  updateOnExit: "Install updates on close",
  updateOnExitHint: "Downloads new versions in the background and installs them when you close Paperlike.",
  updateCheck: "Check for updates",
  updateChecking: "Checking for updates…",
  updateLatest: "You're on the latest version.",
  updateInstalling: (v: string) => `Updating to ${v}…`,
  autostart: IS_MAC ? "Open at login" : "Start with Windows",
  autostartHint: "Opens Paperlike when you sign in.",
  tray: "Keep running in the tray",
  trayHint: "Closing keeps Paperlike in the notification area. Quit from the tray icon. Sync and updates always finish first.",
  noteAssoc: "Open .note files with Paperlike",
  noteAssocHint: `Double-clicking a .note file in ${FILES_APP} opens it here.`,
  noteAssocDone: `Paperlike will open .note files from ${FILES_APP}.`,
  settingsSync: "Sync",
  gitSync: "Sync with GitHub",
  gitSyncHint: "Keeps your notes in sync with a git repository.",
  gitSyncNow: "Sync now",
  gitSyncWhen: "Runs on start, on close, and two minutes after you leave a changed note.",
  gitSyncPickTitle: "Folder of your notes repository",
  gitSyncNoFolder: "No folder chosen",
  gitSyncPick: "Choose folder",
  gitSyncChange: "Change folder",
  gitSyncRemote: (url: string) => `Remote: ${url}`,
  gitSyncLast: (when: string) => `Last synced ${when}`,
  gitSyncNever: "Not synced yet. It runs the next time Paperlike starts or closes.",
  gitSyncing: "Syncing…",
  gitSyncConflictLine: (n: number) => (n === 1 ? "1 file waits for you to pick a version." : `${n} files wait for you to pick a version.`),
  gitSyncErrors: {
    "no-git": IS_MAC
      ? "Git isn't installed. Install the Xcode Command Line Tools (xcode-select --install), then restart Paperlike."
      : "Git isn't installed. Install Git for Windows, then restart Paperlike.",
    "folder-missing": "The sync folder isn't there anymore. Choose it again.",
    "not-repo": "This folder isn't a git repository. Pick the folder you cloned.",
    "no-remote": "This repository has no remote to sync with.",
    detached: "The repository isn't on a branch. Check out your branch in it first.",
    auth: "The remote didn't accept your sign-in. Push once from a terminal to sign in, then Paperlike can sync too.",
    offline: "Couldn't reach the remote. Paperlike tries again next time.",
    rejected: "The remote refused the push. Paperlike tries again next time.",
    stage: "Git couldn't add some files. A repository inside the folder can cause this.",
    commit: "Git couldn't make a commit. Check that user.name and user.email are set.",
    merge: "Git couldn't merge the remote changes.",
    other: "Sync didn't finish.",
  },
  gitSyncChipSyncing: "Syncing",
  gitSyncChipDone: "Synced",
  gitSyncChipError: "Sync didn't finish",
  gitSyncChipConflict: "Sync conflict",
  gitSyncChipHide: "Hide",
  gitSyncConflictTitle: "Pick a version",
  gitSyncConflictIntro:
    "These files changed on this computer and in the repository since the last sync. Choose which version to keep. The other one stays in the repository's history.",
  gitSyncConflictTimes: (mine: string, theirs: string) =>
    [mine && `This computer: ${mine}`, theirs && `Repository: ${theirs}`].filter(Boolean).join("  ·  "),
  gitSyncKeepMine: "Keep mine",
  gitSyncKeepTheirs: "Keep theirs",
  gitSyncOpenNote: "Open note",
  gitSyncConflictLater: "Later",
  replayTour: "Play the welcome tour",

  saveSaving: "Saving…",
  saveUnsaved: "Unsaved",
  saveSaved: "Saved",
  openNoteFirst: "Open a note first",
  nothingToSave: "Nothing to save",
  noNotesToExport: "No notes to export",
  importMarkdownTitle: "Import a Paperlike Markdown export",
  homeDragHint:
    "Drag a notebook onto another to group them, and drag tiles to reorder.",
  shortcutsTitle: "Keyboard shortcuts",
  hideTitle: "Hide title",
  showTitle: "Show the title",
  checklistTitle: "Checklist",
  checklistEmpty: "Nothing here yet.",
  checklistLeft: (n: number) => (n === 0 ? "All done" : `${n} to do`),
  checklistAdd: "Add a task…",
  checklistHint: "Enter adds a task · Shift+Enter adds a note",
  checklistClearDone: (n: number) => `Clear ${n} done`,
  calendarSwitch: "Google Calendar",
  calendarHint: "Adds a top-right button that opens Google Calendar beside your notes.",
  checklistSaveFailed: "Couldn't save the checklist.",
  checklistFile: "Checklist file",
  checklistFileHint:
    "A Markdown file you can edit anywhere. Put it in your notes repo to sync it with git.",
  checklistFileDefault: "Default (AppData)",
  checklistFilePick: "Choose file…",
  checklistFileChange: "Change file…",
  checklistFileUseDefault: "Use default",
  checklistFilePickTitle: "Checklist Markdown file",
  settingsChecklist: "Checklist",
  sidebarAutoHide: "Auto-hide the note list. It slides out when the mouse reaches the left edge.",
  autohideModeNone: "Pinned",
  autohideModeNoneDesc: "Always stays open",
  autohideModeDynamic: "Dynamic",
  autohideModeDynamicDesc: "Adapts to scroll & content",
  autohideModeHover: "Hover only",
  autohideModeHoverDesc: "Reveals on mouse hover",
  autohideTitleCurrent: (modeName: string) => `Auto-collapse: ${modeName}`,
  showNoteList: "Show note list",
  titleAutoHide:
    "Auto-hide title when you scroll the canvas down. Show the title again when you scroll back to the top.",
  hideToolRow: "Hide the tool row",
  showToolRow: "Show the tool row",
  fullscreen: "Full screen (F11)",
  transfer: "Move this key to another computer",
  transferHint: "This computer lets go of the key. The next computer can paste it. Two moves in each 3-month window.",
  transferLeft: (n: number) =>
    n === 1 ? "1 move left in this 3-month window." : `${n} moves left in this 3-month window.`,
  transferGo: "Move the key",
  transferDone: "This computer let go of the key. Paste it on the next one.",
  uninstall: "Uninstall",
  uninstallTitle: "Uninstall Paperlike",
  uninstallWipe: "Also wipe your notes and Paperlike's data on this PC?",
  uninstallWarn:
    "If you turn this on, Paperlike deletes the notebooks on your Home, the Paperlike documents folder, and its settings and activation. This can't be undone.",
  uninstallGo: "Uninstall",
  uninstallCancel: "Cancel",
  personalUninstallNote: IS_MAC
    ? "This copy of Paperlike isn't in an app bundle. Delete the program file when you're done."
    : "This copy is the Paperlike.exe you launched. Delete that file when you're done.",
  macUninstalled: "Paperlike was moved to the Trash. Empty the Trash to remove it for good.",

  feedbackButton: "Feedback",
  feedbackGuide:
    "Give feedback, send me good wishes, or simply write the most offensive thing you can think of. – No judging. – You can do all of these here anonymously and messages will land directly in my inbox. If I write back, you can answer on that same note.\nYours truly, the developer",
  feedbackSend: "Send",
  feedbackWriteBack: "Write back",
  feedbackFailed: "Couldn't send that. Try again.",
  feedbackPast: "Past messages",
  feedbackEmpty: "Nothing sent from this computer yet.",
  feedbackYou: "You",
  feedbackReply: "Reply",

  tourSkipLater: "No problem. You can replay the tour any time from Settings, General.",
  tourOk: "OK",
  tourBack: "Back",
  tourNext: "Next",
  tourSkip: "Skip tour",
  tourDone: "Finish",
  tourStart: "Show me around",
  tourLater: "Not now",
  tourDoThis: "Do that, then continue.",
  tourStepOf: (n: number, total: number) => `${n} of ${total}`,
  tourIntro:
    "Hi! Want a quick tour? It takes about two minutes, and you can leave at any point.",
  tourStudyTitle: "Your TUM folders",
  tourStudyReady: (root: string) =>
    `They're ready in ${root}: a notebook for each first-semester lecture, each with a Material folder for the PDFs, plus an Exercises folder per course.`,
  tourStudyOffer:
    "Studying Aerospace at TUM? Settings → Study can lay out a notebook for each first-semester lecture, with Material and Exercises folders. You can do that later too.",

  studyTitle: "Are you a TUM Aerospace student?",
  studyIntro:
    "Paperlike can make a TUM folder for the first semester: a notebook for each lecture, a Material folder in each one for the PDFs, and an Exercises folder for each course.",
  studyLocation: "Location",
  studyChange: "Change…",
  studyCreateFolders: "Create the folders and notebooks",
  studyMoodle: "Turn on the Moodle course browser",
  studyYes: "Yes, set it up",
  studyNo: "No",
  studyLater: "Ask me later",
  studyWorking: "Setting it up…",
  studyCreatedIn: (root: string) => `Created in ${root}`,
  studyKept: "Anything already there was left as it is.",
  studyNotebooksHeading: "Notebooks",
  studyFoldersHeading: "Folders",
  studyNone: "Nothing new was written.",
  studyOpenHome: "Open Home",
  settingsStudy: "Study",
  studyMoodleSwitch: "Moodle course browser",
  studyMoodleHint:
    "Adds a Moodle button to TUM notebooks that opens the course at the current week.",
  studyCreateButton: "Create the TUM Aerospace setup…",
  moodleSignIn: "Sign in to TUM Moodle in this pane.",
  moodleSigningIn: "Signing in…",
  moodleMfaPrompt: "Enter the 6-digit code from your authenticator app",
  moodleMfaRetry: "That code wasn't accepted. Try the next one",
  moodleMfaConfirm: "Confirm",
  moodleMfaChecking: "Checking…",
  moodleTotpOffer: "Fill codes automatically…",
  moodleTotpRedo: "Set up again…",
  moodleTotpRejected: "Paperlike's code wasn't accepted. Enter one from your app",
  moodleTotpTitle: "Automatic two-factor codes",
  moodleTotpFind:
    "In TUMonline below, sign in if asked and click Register TOTP. Paperlike picks up the new key from the page by itself.",
  moodleTotpRisk:
    "The key is stored encrypted for your Windows user, so anyone signed in as you on this PC could pass TUM's two-factor check.",
  moodleTotpPaste: "Or paste the key shown under the QR code",
  moodleTotpUseKey: "Use key",
  moodleTotpCancel: "Cancel",
  moodleTotpFoundTitle: "Key saved",
  moodleTotpConfirm:
    "Paperlike typed the current code into TUMonline. Give the token a name such as Paperlike if asked, then confirm it there.",
  moodleTotpBackup: "You can also scan the QR code with your phone, so both keep working.",
  moodleTotpRefill: "Type code again",
  moodleTotpDone: "Done",
  moodleTotpForget: "Remove automatic two-factor codes",
  moodleTotpForgetHint:
    "Deletes the saved key. Also remove the Paperlike token in TUMonline under Two-factor authentication.",
  moodleTotpForgetDone: "Automatic two-factor codes removed.",
  moodleTotpNone:
    "No automatic codes set up. Choose Fill codes automatically when the Moodle pane asks for one.",
  moodleSaveOffer:
    "Save Moodle sign-in on this PC? Stored only locally and encrypted for your Windows user.",
  moodleSaveYes: "Save sign-in",
  moodleSaveNo: "Not now",
  moodleSaveDone: "Moodle sign-in saved on this PC.",
  moodleForgetLogin: "Forget Moodle sign-in",
  moodleForgetHint: "Deletes the saved username and password used to sign in automatically.",
  moodleForgetDone: "Saved Moodle sign-in removed.",
  moodleNoSavedLogin: "No Moodle sign-in is saved on this PC.",
  moodlePasswordFailed: "Automatic sign-in failed",
  moodlePasswordHint: "Your saved password was rejected. Enter your updated Moodle password to sign in.",
  moodlePasswordPlaceholder: "Moodle password",
  moodlePasswordSave: "Save",
  moodlePasswordSaving: "Saving…",
  moodlePasswordCancel: "Cancel",

  settingsDrawing: "Drawing & pen",
  penEnabled: "Pen input",
  penEnabledHint: "When off, the pen acts like a mouse.",
  penAlwaysDraws: "Pen always draws",
  penAlwaysDrawsHint: "The pen uses your last pen or marker, even in Select. Mouse and touch keep the tool.",
  penPressure: "Pen pressure",
  penPressureHint: "Lines get thicker where you press harder.",
  palmRejection: "Palm rejection",
  palmRejectionHint: "Ignores touch while you write. Scrolling and the touchpad still work.",
  settingsScrolling: "Scrolling",
  reverseHorizontalScroll: "Reverse horizontal scroll",
  reverseHorizontalScrollHint: "Sideways swipes and Shift + scroll move the page the other way. Up and down stay the same.",

};

export type TourUntil = "opened-notebook" | "note-open" | "ribbon-file" | "ribbon-edit" | "ribbon-draw" | "pdf-on" | "back-home";

export type TourStep = {
  /** Short heading above the text. */
  title: string;
  text: string;
  /** `data-tour` anchor, or "center" for a free-floating card. */
  at: string;
  /** Used when `at` is missing or is an empty container (e.g. Home with no notebooks yet). */
  fallbackAt?: string;
  /** Next stays off until this is true. */
  until?: TourUntil;
  /** Shown under the text while `until` is not met. */
  hint?: string;
  /**
   * Highlight with a ring only (no dim overlay) so the user can see and use the
   * target — tiles, the page, ribbon tabs, PDF Preview, etc.
   */
  clearSpot?: boolean;
};

/**
 * The moving tour, in the order a first session goes: find your notebooks,
 * open one, write on the page, the tool tabs left to right, then the helpers on
 * the right of the bar. Step 0 of the card is `messages.tourIntro`.
 */
export const tourSteps: TourStep[] = [
  {
    title: "Home",
    text: "Every tile here is a notebook: a plain folder on this PC with your notes inside. There's no account and no sync, so the files stay yours.",
    at: "home-grid",
    fallbackAt: "home-blank",
  },
  {
    title: "Bring in notes",
    text: "Add brings in a folder you already have, or searches this PC for notes. To group tiles, drag one onto another, like apps on a phone.",
    at: "home-add",
  },
  {
    title: "Open a notebook",
    text: "Click a tile to open it, or New note to start on a blank page. The tour continues inside.",
    at: "home-grid",
    fallbackAt: "home-blank",
    until: "opened-notebook",
    hint: "Click a notebook tile or New note.",
    clearSpot: true,
  },
  {
    title: "Your notes",
    text: "The notes in this notebook are listed on the left. A new note starts without a name, and Add today above the page puts today's date in front of its title.",
    at: "nb-sidebar",
    until: "note-open",
    hint: "Open a note, or click New note to start one.",
    clearSpot: true,
  },
  {
    title: "The page",
    text: "The page works like paper. Click anywhere to type, drag boxes where you want them, paste images, or draw right on it. Everything saves on its own.",
    at: "nb-canvas",
    clearSpot: true,
  },
  {
    title: "File",
    text: "File saves right away, although saving also happens on its own, and exports one note or several to PDF or Markdown.",
    at: "nb-file",
    until: "ribbon-file",
    hint: "Click the File tab.",
    clearSpot: true,
  },
  {
    title: "Edit",
    text: "Edit has text styles, lists, tables, math, folds and media.",
    at: "nb-edit",
    until: "ribbon-edit",
    hint: "Click the Edit tab.",
    clearSpot: true,
  },
  {
    title: "Draw",
    text: "Draw has pens, markers, shapes and arrows. A pen with pressure works right away. Ctrl-click tabs to keep several open at once.",
    at: "nb-draw",
    until: "ribbon-draw",
    hint: "Click the Draw tab.",
    clearSpot: true,
  },
  {
    title: "PDF Preview",
    text: "PDF Preview shows the pages an export would make, and you can keep editing on them. Shift-drag a page to reorder it.",
    at: "nb-pdf",
    until: "pdf-on",
    hint: "Turn on PDF Preview.",
    clearSpot: true,
  },
  {
    title: "Quick question",
    text: keyLabel("Type a question here and press Enter for a short answer in a small card. Ctrl+K jumps here from anywhere, and the clock on the right lists this session's questions."),
    at: "quick-ask",
    clearSpot: true,
  },
  {
    title: "Calculator and Analyze",
    text: "The calculator works like a Casio fx-991EX. Analyze lets you drag over any part of the screen, such as a formula or a figure, and ask about it.",
    at: "quick-tools",
    clearSpot: true,
  },
  {
    title: "Study",
    text: keyLabel("Study (Ctrl+J, or right-click the page) holds the AI tools: a chat beside the note, Quiz me, study sheets from several notes, your quiz results, and which AI to use."),
    at: "nb-ask",
    clearSpot: true,
  },
  {
    title: "Moodle",
    text: "Course notebooks get a Moodle button here. It opens the matching course and week beside your note.",
    at: "nb-moodle",
    fallbackAt: "nb-ask",
  },
  {
    title: "Back to Home",
    text: "Click Home to get back to your notebooks.",
    at: "nb-home",
    until: "back-home",
    hint: "Click the Home button.",
    clearSpot: true,
  },
  {
    title: "You're set",
    text: "To back up a notebook, copy its folder. You can replay this tour any time from Settings, General.",
    at: "home-settings",
  },
];

/** Home explanation, then the study-folder step, then the rest of the tour. */
export function tourStepsFor(studyPreset?: string | null, studyRoot?: string | null): TourStep[] {
  const study: TourStep = {
    title: messages.tourStudyTitle,
    text: studyPreset
      ? messages.tourStudyReady(studyRoot?.trim() || "your TUM folder")
      : messages.tourStudyOffer,
    at: "home-grid",
    fallbackAt: "home-blank",
  };
  return [tourSteps[0], study, ...tourSteps.slice(1)];
}
