import { lazy } from "react";

/** The panels with heavy libraries load when first shown, so opening a chat never waits for them: CodeMirror with Files, xterm.js with Terminal. */
export const FilesPanel = lazy(() => import("./files/FilesPanel").then((m) => ({ default: m.FilesPanel })));
export const TerminalPanel = lazy(() => import("./terminal/TerminalPanel").then((m) => ({ default: m.TerminalPanel })));
