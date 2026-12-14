import { describe, expect, it } from "vitest";
import { commandLine } from "./command";

describe("commandLine", () => {
  it("shows the host's JSON argv as a shell line", () => {
    expect(commandLine('["python3","hello.py"]')).toBe("python3 hello.py");
  });
  it("quotes words a shell would split or expand, so the line stays exact", () => {
    expect(commandLine('["rm","-rf","my files","it\'s","$HOME","*.py"]')).toBe("rm -rf 'my files' 'it'\\''s' '$HOME' '*.py'");
    expect(commandLine('["echo",""]')).toBe("echo ''");
  });
  it("leaves a shell line as it came", () => {
    expect(commandLine("npm test && ls")).toBe("npm test && ls");
    expect(commandLine('["not", 3]')).toBe('["not", 3]');
    expect(commandLine("[broken")).toBe("[broken");
  });
});
