/** A reviewed check is an explicit action only in the composer that received it.
 * The ordinary draft persisted across chats contains its editable text alone. */
export class CheckDraft extends CustomEvent<string> {
  constructor(event: string, text: string, readonly origin: {
    chat: string; project: string; job: string; parent?: string | null;
  }) {
    super(event, { detail: text });
  }
}
