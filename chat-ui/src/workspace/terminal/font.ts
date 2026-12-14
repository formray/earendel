import bold from "../../../../packaging/fonts/JetBrainsMonoNerdFontMono-Bold.ttf?url";
import regular from "../../../../packaging/fonts/JetBrainsMonoNerdFontMono-Regular.ttf?url";

/** The bundled Nerd Font (OFL, packaging/fonts), first in the terminal's font list so prompt glyphs draw. */
export const TERMINAL_FONT = `"JetBrainsMono Nerd Font Mono", ui-monospace, "SF Mono", Menlo, monospace`;

let loading: Promise<unknown> | null = null;

/** Loads the bundled font once; xterm measures its cells, so it opens after this. */
export function loadTerminalFont() {
  loading ??= Promise.all(
    [
      new FontFace("JetBrainsMono Nerd Font Mono", `url(${regular})`, { weight: "400" }),
      new FontFace("JetBrainsMono Nerd Font Mono", `url(${bold})`, { weight: "700" }),
    ].map((f) => f.load().then((loaded) => document.fonts.add(loaded))),
  ).catch(() => undefined);
  return loading;
}
