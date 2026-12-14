import { createContext, useContext, type ReactNode } from "react";

/** What the frame tells every view: whether the sidebar shows, and how to show or hide it. */
export type FrameState = { sidebar: boolean; onShowSidebar: () => void; onToggleSidebar: () => void };
export const FrameContext = createContext<FrameState>({ sidebar: true, onShowSidebar: () => {}, onToggleSidebar: () => {} });
export const useFrame = () => useContext(FrameContext);

/**
 * The window: the chat list on the left, the main view (a conversation or a page), the right-side
 * panel (Files, Changes, Terminal, Browser), the bottom strip (terminal) under them and the status bar
 * across the window's foot. Each area fills its slot from App.tsx; a slot left empty takes no room.
 */
export function Frame({ sidebar, main, panel, bottom, status }: { sidebar?: ReactNode; main: ReactNode; panel?: ReactNode; bottom?: ReactNode; status?: ReactNode }) {
  return (
    <div className="flex h-full flex-col">
      <div className="relative flex min-h-0 flex-1">
        {sidebar}
        {main}
        {panel}
      </div>
      {bottom}
      {status}
    </div>
  );
}
