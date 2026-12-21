import { create } from "zustand";

// The visible composer lends this action only while empty. Its local selections are newer
// than the saved draft, and a card must never fill, clear or restore the person's input.
export const useIdleComposer = create<{ sender: { id: string; send: (text: string, parentId: string) => Promise<void> } | null }>(() => ({ sender: null }));
