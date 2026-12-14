import type { Conversation } from "@/contract";

/** Something changed after the person last looked (inventory 1.11). The read mark itself leaves `updated_at` (1.29.2). */
export const isUnread = (c: Conversation) => c.last_read_at != null && c.updated_at > c.last_read_at;

/** On screen: mark it read when it is unread, and the first time it is seen (so it can become unread later). */
export const shouldMarkRead = (c: Conversation) => c.last_read_at == null || isUnread(c);
