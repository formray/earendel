import { create } from "zustand";

/** A shell tab: a local id, its title («zsh 1»), its folder, whether the host fenced it and whether the shell ended. */
export type ShellTab = { id: string; title: string; cwd: string; fenced: boolean; ended: boolean };

/** The person's shells, one set for the whole window: the Terminal tab and the bottom strip show the same ones. `shown` null is «Arc's commands». */
export const useShells = create<{ shells: ShellTab[]; shown: string | null }>(() => ({ shells: [], shown: null }));
