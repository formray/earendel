import { useEffect, useState, type ReactNode } from "react";
import { Tooltip } from "radix-ui";
import { Copy, FileText, FolderGit2, MoreHorizontal, Pencil, Pin, Plus, Search, Trash2 } from "lucide-react";
import { Frame, FrameContext } from "@/frame/Frame";
import { PageFrame } from "@/frame/PageFrame";
import { TopBar } from "@/frame/TopBar";
import {
  Badge,
  Button,
  Chips,
  ConfirmDialog,
  Dialog,
  EmptyState,
  Field,
  GroupLabel,
  IconButton,
  Input,
  Kbd,
  List,
  ListRow,
  Menu,
  MenuItem,
  MenuLabel,
  MenuSeparator,
  NameDialog,
  Notice,
  Section,
  Segmented,
  Select,
  Spinner,
  Switch,
  Tabs,
  TextArea,
  Tip,
} from "@/kit";

const COLORS = ["bg", "panel", "raised", "line", "ink", "muted", "faint", "accent", "accent-soft", "fill", "ok", "warn", "bad"];
const TYPE = [
  ["text-page", "Settings"],
  ["text-title", "Delete this chat?"],
  ["text-ui", "Arc answers here and works on projects on this Mac."],
  ["text-small", "Ran npm test: 42 passed in 3.1 s."],
  ["text-caption", "Today, 09:41"],
] as const;
const RADII = ["chip", "control", "menu", "card", "dialog"];

function Specimen({ name, children }: { name: string; children: ReactNode }) {
  return (
    <div className="flex items-start gap-6 border-b border-line py-4 last:border-0">
      <code className="w-40 shrink-0 pt-1.5 text-[12px] text-faint">{name}</code>
      <div className="flex min-w-0 flex-1 flex-wrap items-center gap-3">{children}</div>
    </div>
  );
}

export function Reference() {
  const [dark, setDark] = useState(() => matchMedia("(prefers-color-scheme: dark)").matches);
  const [sidebar, setSidebar] = useState(true);
  const [level, setLevel] = useState<"system" | "light" | "dark">("system");
  const [model, setModel] = useState("inkling");
  const [filter, setFilter] = useState<"all" | "running" | "failed">("all");
  const [tab, setTab] = useState<"files" | "changes" | "terminal">("changes");
  const [on, setOn] = useState(true);
  const [dialog, setDialog] = useState<"plain" | "tall" | "confirm" | "name" | null>(null);
  const [format, setFormat] = useState<"md" | "json">("md");
  useEffect(() => {
    document.documentElement.dataset.theme = dark ? "dark" : "light";
  }, [dark]);

  return (
    <Tooltip.Provider>
      <FrameContext value={{ sidebar, onShowSidebar: () => setSidebar(true), onToggleSidebar: () => setSidebar((v) => !v) }}>
        <Frame
          sidebar={
            sidebar && (
              <nav className="flex w-[264px] shrink-0 flex-col border-r border-line bg-panel">
                <div className="flex h-[var(--topbar)] items-center pr-3 pl-[calc(var(--traffic-inset)+12px)]">
                  <span className="text-[14px] font-semibold tracking-tight">Earendel</span>
                  <IconButton label="Hide the sidebar" className="ml-auto" onClick={() => setSidebar(false)}>
                    <MoreHorizontal size={16} />
                  </IconButton>
                </div>
                <div className="px-2">
                  <GroupLabel action={<Plus size={13} />}>Pinned</GroupLabel>
                  <div className="rounded-[8px] bg-raised px-2 py-1.5 text-[13.5px] shadow-raised">Greeter in Rust</div>
                  <div className="px-2 py-1.5 text-[13.5px] text-muted">Plan the bench run</div>
                  <GroupLabel>Today</GroupLabel>
                  <div className="px-2 py-1.5 text-[13.5px] text-muted">A hello script that prints a greeting</div>
                </div>
              </nav>
            )
          }
          main={
            <PageFrame
              title="Components"
              wide
              actions={
                <Segmented
                  label="Appearance"
                  value={dark ? "dark" : "light"}
                  options={[
                    { id: "light", label: "Light" },
                    { id: "dark", label: "Dark" },
                  ]}
                  onChange={(v) => setDark(v === "dark")}
                />
              }
            >
              <Section title="Colours" hint="Tokens in index.css; Settings › Appearance sets them per theme and accent.">
                <div className="grid grid-cols-7 gap-2">
                  {COLORS.map((c) => (
                    <div key={c} className="text-[11.5px] text-muted">
                      <div className="mb-1 h-10 rounded-[8px] border border-line" style={{ background: `var(--${c})` }} />
                      {c}
                    </div>
                  ))}
                </div>
              </Section>

              <Section title="Type" hint="One scale: text-page, text-title, text-ui, text-small, text-caption.">
                <List>
                  {TYPE.map(([cls, text]) => (
                    <li key={cls} className="flex items-baseline gap-6 px-4 py-3">
                      <code className="w-28 shrink-0 text-[12px] text-faint">{cls}</code>
                      <span className={cls}>{text}</span>
                    </li>
                  ))}
                </List>
              </Section>

              <Section title="Shape and depth" hint="Radius grows with the element's rank; two shadows, raised and pop.">
                <div className="flex flex-wrap gap-4">
                  {RADII.map((r) => (
                    <div key={r} className="flex h-20 w-28 items-end border border-line bg-raised p-2 text-[11.5px] text-muted shadow-raised" style={{ borderRadius: `var(--radius-${r})` }}>
                      {r}
                    </div>
                  ))}
                  <div className="flex h-20 w-28 items-end rounded-card border border-line bg-raised p-2 text-[11.5px] text-muted shadow-pop">shadow-pop</div>
                </div>
              </Section>

              <Section title="Controls">
                <div className="rounded-card border border-line bg-raised px-4">
                  <Specimen name="Button">
                    <Button variant="primary">Start the job</Button>
                    <Button>Open in Finder</Button>
                    <Button variant="quiet">Not now</Button>
                    <Button variant="danger">
                      <Trash2 size={14} />
                      Delete
                    </Button>
                    <Button disabled>Downloading</Button>
                    <Button size="sm">Small</Button>
                    <Button size="xs">Extra small</Button>
                  </Specimen>
                  <Specimen name="IconButton, Tip">
                    <IconButton label="Search chats (⌘K)">
                      <Search size={16} />
                    </IconButton>
                    <IconButton label="Copy">
                      <Copy size={16} />
                    </IconButton>
                    <Tip text="Shows on hover and keyboard focus">
                      <span tabIndex={0} className="focus-ring rounded-chip text-[13px] text-muted underline decoration-dotted">
                        Hover me
                      </span>
                    </Tip>
                    <Kbd>⌘K</Kbd>
                    <Spinner className="text-accent" />
                  </Specimen>
                  <Specimen name="Input, TextArea, Field">
                    <div className="w-64">
                      <Input placeholder="Name of the folder" />
                    </div>
                    <Field label="Work folder" value="~/Projects" onSave={() => {}} />
                    <div className="w-full">
                      <TextArea placeholder="What should Arc remember?" />
                    </div>
                  </Specimen>
                  <Specimen name="Switch">
                    <Switch label="Keep the Mac awake while Arc works" checked={on} onChange={setOn} />
                    <span className="text-[13px] text-muted">Keep the Mac awake while Arc works</span>
                  </Specimen>
                  <Specimen name="Segmented">
                    <Segmented
                      label="Appearance"
                      value={level}
                      onChange={setLevel}
                      options={[
                        { id: "system", label: "Like the Mac" },
                        { id: "light", label: "Light" },
                        { id: "dark", label: "Dark" },
                      ]}
                    />
                  </Specimen>
                  <Specimen name="Select">
                    <Select
                      label="Model"
                      value={model}
                      onChange={setModel}
                      options={[
                        { id: "inkling", label: "Inkling 2 Mini" },
                        { id: "qwen", label: "Qwen3.8 27B" },
                        { id: "gemma", label: "Gemma 4 E4B" },
                      ]}
                    />
                  </Specimen>
                  <Specimen name="Chips">
                    <Chips
                      label="Jobs"
                      value={filter}
                      onChange={setFilter}
                      options={[
                        { id: "all", label: "All", count: 12 },
                        { id: "running", label: "Running", count: 1 },
                        { id: "failed", label: "Failed", count: 2 },
                      ]}
                    />
                  </Specimen>
                  <Specimen name="Tabs">
                    <div className="w-full">
                      <Tabs
                        label="Side panel"
                        value={tab}
                        onChange={setTab}
                        options={[
                          { id: "files", label: "Files" },
                          { id: "changes", label: "Changes", count: 3 },
                          { id: "terminal", label: "Terminal" },
                        ]}
                      />
                    </div>
                  </Specimen>
                  <Specimen name="Menu">
                    <Menu label="Chat" trigger={<Button>Chat menu</Button>}>
                      <MenuLabel>Greeter in Rust</MenuLabel>
                      <MenuItem shortcut="⌥-click">
                        <Pin size={14} />
                        Pin
                      </MenuItem>
                      <MenuItem>
                        <Pencil size={14} />
                        Rename
                      </MenuItem>
                      <MenuItem disabled>
                        <FolderGit2 size={14} />
                        Move to project
                      </MenuItem>
                      <MenuSeparator />
                      <MenuItem danger>
                        <Trash2 size={14} />
                        Delete
                      </MenuItem>
                    </Menu>
                  </Specimen>
                  <Specimen name="Dialog (also tall), ConfirmDialog, NameDialog">
                    <Button onClick={() => setDialog("plain")}>Dialog</Button>
                    <Button onClick={() => setDialog("tall")}>Tall dialog</Button>
                    <Button onClick={() => setDialog("confirm")}>Confirm</Button>
                    <Button onClick={() => setDialog("name")}>Name</Button>
                  </Specimen>
                  <Specimen name="Badge">
                    <Badge>3 files</Badge>
                    <Badge tone="accent">New</Badge>
                    <Badge tone="ok">Delivered</Badge>
                    <Badge tone="warn">Waiting for you</Badge>
                    <Badge tone="bad">Failed</Badge>
                  </Specimen>
                </div>
              </Section>

              <Section title="Lists and states" action={<Button size="sm">Add a routine</Button>}>
                <List label="Routines">
                  <ListRow title="Morning summary" detail="Every weekday at 08:30, last ran 2 hours ago" leading={<FileText size={16} />}>
                    <Switch label="Morning summary" checked onChange={() => {}} />
                  </ListRow>
                  <ListRow title="Check the bench" detail="Opens the chat it ran in" onClick={() => {}} leading={<FileText size={16} />} />
                </List>
                <div className="mt-4">
                  <Notice tone="bad" action={<Button size="sm">Try again</Button>}>
                    The host did not answer: Earendel may be starting.
                  </Notice>
                  <Notice tone="warn">Downloading Qwen3.8 27B: 41%.</Notice>
                  <Notice tone="plain">Arc remembers only what you confirm.</Notice>
                  <EmptyState icon={<FileText size={22} />} title="No artifacts yet">
                    Files Arc delivers in a chat appear here.
                  </EmptyState>
                </div>
              </Section>

              <Section title="Top bar" hint="52 px, drags the window in the shell; with the sidebar hidden it leaves 92 px to the traffic lights.">
                <div className="overflow-hidden rounded-card border border-line bg-bg">
                  <TopBar>
                    <span className="text-[14px] font-medium">Greeter in Rust</span>
                  </TopBar>
                  <div className="px-4 py-3 text-[12.5px] text-muted">Hide the sidebar to see the inset and the button that shows it again.</div>
                </div>
              </Section>
            </PageFrame>
          }
        />
      </FrameContext>
      {dialog === "plain" && (
        <Dialog
          title="Export the chat"
          description="A Markdown file with every message and the names of attached files."
          onClose={() => setDialog(null)}
          footer={
            <>
              <Button variant="quiet" onClick={() => setDialog(null)}>
                Cancel
              </Button>
              <Button variant="primary" onClick={() => setDialog(null)}>
                Export
              </Button>
            </>
          }
        >
          <div className="flex items-center gap-3">
            <Select
              label="Format"
              value={format}
              onChange={setFormat}
              options={[
                { id: "md", label: "Markdown" },
                { id: "json", label: "JSON" },
              ]}
            />
            <Menu label="More" trigger={<Button>More</Button>}>
              <MenuItem>Include thinking</MenuItem>
              <MenuItem>Include tool output</MenuItem>
            </Menu>
          </div>
        </Dialog>
      )}
      {dialog === "tall" && (
        <Dialog
          tall
          width={560}
          title="Undo these changes?"
          description="Arc's changes to 24 files in greeter-app go back to how they were before the job."
          onClose={() => setDialog(null)}
          footer={
            <>
              <Button variant="quiet" onClick={() => setDialog(null)}>
                Cancel
              </Button>
              <Button variant="danger" onClick={() => setDialog(null)}>
                Undo the changes
              </Button>
            </>
          }
        >
          <List>
            {Array.from({ length: 24 }, (_, i) => (
              <ListRow key={i} title={`src/greeter/part_${i + 1}.rs`} detail={i % 3 ? "modified, +4 −1" : "added, +18"} />
            ))}
          </List>
        </Dialog>
      )}
      {dialog === "confirm" && (
        <ConfirmDialog
          title="Delete this chat?"
          text="“Greeter in Rust” and its attached files are deleted. Project folders on this Mac are never deleted with a chat."
          action="Delete"
          danger
          onConfirm={() => {}}
          onClose={() => setDialog(null)}
        />
      )}
      {dialog === "name" && <NameDialog title="Rename the chat" initial="Greeter in Rust" onSubmit={() => {}} onClose={() => setDialog(null)} />}
    </Tooltip.Provider>
  );
}
