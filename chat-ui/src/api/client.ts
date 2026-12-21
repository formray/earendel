import type {
  AnswerApproval, Approval, ApprovalList, ApprovalStatus, Attachment, ContinueAnswer, Conversation, ConversationList,
  CreateConversation, DocumentHits, EditAnswer, EditMessage, Folder, FolderInput, FolderList, ForkConversation, Job, JobList,
  Message, ModelList, PatchConversation, PatchSettings, ProjectFiles, RateAnswer, Regenerate, SearchHits, SendMessage,
  SendResult, Settings, Snapshot, SpeakRequest, StopResult, SystemInfo, TurnList, ImportStatus,
} from "@/contract";

export type ApprovalFilter = ApprovalStatus | "all";

/** A call's numbers for voice.log (contract 1.26.0's whitelist; the host drops any other key). */
export type VoiceLogLine = { event: "open" | "retry" | "dead" | "level" | "stop" | "out" } & Record<string, string | number | boolean>;

/** Where the chat API is and how to authenticate (chat-protocol §2). */
export type Endpoint = { base: string; token?: string };

declare global {
  interface Window {
    /** Set by the shell before the page's scripts run when it loads the UI from its own bundle. */
    __EARENDEL__?: { base?: string; token?: string };
  }
}

export const SAME_ORIGIN_BASE = "/earendel/chat/v1";

/**
 * The shell's injected endpoint first; in development the Vite server's token route (the page then
 * authenticates with Bearer and `POST /session`, as in the shell); otherwise the host's own origin
 * with its cookie.
 */
export async function resolveEndpoint(): Promise<Endpoint> {
  const injected = window.__EARENDEL__;
  if (injected?.token || injected?.base) return { base: injected.base ?? SAME_ORIGIN_BASE, token: injected.token };
  if (import.meta.env.DEV) {
    const r = await fetch("/__earendel_dev/token", { cache: "no-store" });
    if (r.ok) return { base: SAME_ORIGIN_BASE, token: (await r.text()).trim() };
  }
  return { base: SAME_ORIGIN_BASE };
}

export class ApiError extends Error {
  /** `body`: the refusal as the host sent it, parsed (undefined when it was not JSON): its own fields
   * (`reason`, `detail`…) whatever their length. */
  constructor(public status: number, public code: string, message: string, public body?: unknown) {
    super(message || code || `HTTP ${status}`);
  }
}

export const newId = () => crypto.randomUUID().replace(/-/g, "");

export class ChatApi {
  constructor(public endpoint: Endpoint) {}

  get base() {
    return this.endpoint.base;
  }

  /** The host's own `/earendel/...` routes (no generated contract): the same endpoint, one level up. */
  host(): ChatApi {
    return new ChatApi({ ...this.endpoint, base: this.base.replace(/\/chat\/v1$/, "") });
  }

  private headers(extra: Record<string, string> = {}): Record<string, string> {
    const h: Record<string, string> = { ...extra };
    if (this.endpoint.token) h["Authorization"] = `Bearer ${this.endpoint.token}`;
    return h;
  }

  async request<T>(method: string, path: string, body?: unknown, extraHeaders?: Record<string, string>): Promise<T> {
    const res = await this.fetch(method, path, body, extraHeaders);
    if (res.status === 204) return undefined as T;
    const text = await res.text();
    return (text ? safeJson(text) : undefined) as T;
  }

  /** The response itself (audio and other bytes); a refusal throws the host's error as `request` does. */
  async fetch(method: string, path: string, body?: unknown, extraHeaders?: Record<string, string>): Promise<Response> {
    const isRaw = body instanceof Blob || body instanceof ArrayBuffer;
    const headers = this.headers(extraHeaders);
    if (body !== undefined && !isRaw) headers["Content-Type"] = "application/json";
    const res = await fetch(this.base + path, {
      method,
      headers,
      credentials: "include",
      body: body === undefined ? undefined : isRaw ? (body as BodyInit) : JSON.stringify(body),
    });
    if (res.ok) return res;
    const text = await res.text();
    // v1 answers `{error: {code, message}}`; the host's older routes answer `{reason}`.
    const refusal = safeJson(text) as { error?: { code?: string; message?: string }; reason?: string } | undefined;
    throw new ApiError(res.status, refusal?.error?.code ?? refusal?.reason ?? "http_" + res.status, refusal?.error?.message ?? refusal?.reason ?? text.slice(0, 200), refusal);
  }

  /** Sets the cookie so plain URLs (images, media, downloads) are authenticated too (§2). */
  openSession = () => this.request<void>("POST", "/session");
  system = () => this.request<SystemInfo>("GET", "/system");

  listConversations(q: { archived?: boolean; pinned?: boolean; folder?: string; q?: string; limit?: number; before?: number } = {}) {
    const p = new URLSearchParams();
    for (const [k, v] of Object.entries(q)) if (v !== undefined && v !== "") p.set(k, String(v));
    const qs = p.toString();
    return this.request<ConversationList>("GET", "/conversations" + (qs ? "?" + qs : ""));
  }
  createConversation = (c: CreateConversation) => this.request<Conversation>("POST", "/conversations", c);
  snapshot = (id: string) => this.request<Snapshot>("GET", `/conversations/${id}`);
  patchConversation = (id: string, p: PatchConversation) => this.request<Conversation>("PATCH", `/conversations/${id}`, p);
  deleteConversation = (id: string) => this.request<void>("DELETE", `/conversations/${id}`);
  send = (id: string, m: SendMessage) => this.request<SendResult>("POST", `/conversations/${id}/messages`, m);
  stop = (id: string, clientId?: string) => this.request<StopResult>("POST", `/conversations/${id}/stop`, { client_id: clientId });
  edit = (messageId: string, m: EditMessage) => this.request<SendResult>("POST", `/messages/${messageId}/edit`, m);
  regenerate = (messageId: string, m: Regenerate) => this.request<SendResult>("POST", `/messages/${messageId}/regenerate`, m);
  /** The ended answer goes on in place (1.14.0). */
  continueAnswer = (messageId: string, c: ContinueAnswer) => this.request<SendResult>("POST", `/messages/${messageId}/continue`, c);
  /** The person's own words as a new sibling of the answer, current at once (1.14.0). */
  editAnswer = (messageId: string, e: EditAnswer) => this.request<SendResult>("PATCH", `/messages/${messageId}`, e);
  /** A new conversation with the branch up to `message_id` (1.14.0). */
  fork = (id: string, f: ForkConversation) => this.request<Conversation>("POST", `/conversations/${id}/fork`, f);
  /** Good, bad or no rating, with an optional note (1.14.0). */
  rate = (messageId: string, r: RateAnswer) => this.request<Message>("POST", `/messages/${messageId}/feedback`, r);
  /** Read Aloud through Earendel's voice: WAV for at most 4000 characters (1.14.0). */
  speak = async (s: SpeakRequest) => (await this.fetch("POST", "/voice/speak", s)).blob();
  /** Dictation on the Mac: the recording as made (WebKit's audio/mp4 or webm), its words back (1.26.0). No
   *  `language`: the host reads the person's EarendelVoiceLanguage. */
  transcribe = (audio: Blob) => this.request<{ text: string }>("POST", "/voice/transcribe", audio, { "Content-Type": audio.type || "application/octet-stream" });
  /** One line of a call's numbers in the app's voice.log, never what the person said (1.26.0). */
  voiceLog = (line: VoiceLogLine) => this.request<void>("POST", "/voice/log", line);
  exportUrl = (id: string, format: "json" | "md") => `${this.base}/conversations/${id}/export?format=${format}`;
  /** The export's text, to be saved where the person chooses. */
  exportText = async (id: string, format: "json" | "md") => (await this.fetch("GET", `/conversations/${id}/export?format=${format}`)).text();

  upload(file: Blob, name: string, conversationId?: string) {
    const h: Record<string, string> = {
      "X-Name": encodeURIComponent(name),
      "Content-Type": file.type || "application/octet-stream",
      "X-Client-Request-Id": newId(),
    };
    if (conversationId) h["X-Conversation-Id"] = conversationId;
    return this.request<Attachment>("POST", "/attachments", file, h);
  }
  attachUrl = (url: string, conversationId?: string) =>
    this.request<Attachment>("POST", "/attachments/url", { url, conversation_id: conversationId, client_request_id: newId() });
  attachment = (id: string) => this.request<Attachment>("GET", `/attachments/${id}`);
  contentUrl = (id: string, download = false) => `${this.base}/attachments/${id}/content${download ? "?download=1" : ""}`;

  searchDocuments = (q: string, conversation?: string) =>
    this.request<DocumentHits>("GET", `/documents/search?q=${encodeURIComponent(q)}${conversation ? `&conversation=${conversation}` : ""}`);
  search = (q: string, limit = 20) => this.request<SearchHits>("GET", `/search?q=${encodeURIComponent(q)}&limit=${limit}`);

  folders = () => this.request<FolderList>("GET", "/folders");
  createFolder = (f: FolderInput) => this.request<Folder>("POST", "/folders", f);
  patchFolder = (id: string, f: FolderInput) => this.request<Folder>("PATCH", `/folders/${id}`, f);
  deleteFolder = (id: string) => this.request<void>("DELETE", `/folders/${id}`);

  /** The answers under way and the app stream position read with them (1.10.0). */
  turns = () => this.request<TurnList>("GET", "/turns");
  /** The first-start import of a 0.5 install's chats (1.51.0); `null` when none ran. */
  importStatus = () => this.request<{ import: ImportStatus | null }>("GET", "/import");
  jobs = (q: { conversation?: string; running?: boolean } = {}) =>
    this.request<JobList>("GET", `/jobs?${new URLSearchParams(Object.entries(q).filter(([, v]) => v !== undefined).map(([k, v]) => [k, String(v)]))}`);
  jobRestart = (id: string, enabled?: boolean) => enabled === undefined
    ? this.request<{ enabled: boolean }>("GET", `/jobs/${id}/restart`)
    : this.request<{ enabled: boolean }>("POST", `/jobs/${id}/restart`, { enabled });
  job = (id: string) => this.request<Job>("GET", `/jobs/${id}`);
  /** Oldest first; `conversation` and `status: "all"` draw a reloaded chat's answered cards again (1.2.0). */
  approvals = (q: { status?: ApprovalFilter; conversation?: string } = {}) =>
    this.request<ApprovalList>("GET", `/approvals?${new URLSearchParams(Object.entries(q).filter(([, v]) => v !== undefined) as [string, string][])}`);
  answer = (id: string, a: AnswerApproval) => this.request<Approval>("POST", `/approvals/${id}`, a);

  models = () => this.request<ModelList>("GET", "/models");
  /** The engine starts the download; `models.updated` follows and `downloading` shows its progress (1.3.0). */
  downloadModel = (model: string) => this.request<unknown>("POST", "/models/download", { model });
  /** The person is typing: the app's own check gives the engine back (1.3.0). At most once a second. */
  activity = () => this.request<void>("POST", "/activity");
  /** Files of the chat's project folder for the `@` picker (1.5.0). */
  projectFiles = (id: string, q: string, limit = 50) =>
    this.request<ProjectFiles>("GET", `/conversations/${id}/project/files?q=${encodeURIComponent(q)}&limit=${limit}`);
  settings = () => this.request<Settings>("GET", "/settings");
  patchSettings = (s: PatchSettings) => this.request<Settings>("PATCH", "/settings", s);
}

function safeJson(text: string): unknown {
  try {
    return JSON.parse(text);
  } catch {
    return undefined;
  }
}
