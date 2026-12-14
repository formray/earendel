import { describe, expect, it } from "vitest";
import type { ProjectInfo } from "@/contract";
import { projectName, statusProject } from "./project";

const info = (o: Partial<ProjectInfo>): ProjectInfo => ({ exists: true, busy: false, ...o });

describe("projectName", () => {
  it("is the host's name, else the folder's", () => {
    expect(projectName(info({ name: "Greeting", dir: "/p/greeting-4d79e7" }))).toBe("Greeting");
    expect(projectName(info({ name: " ", dir: "/p/greeting-4d79e7" }))).toBe("greeting-4d79e7");
  });

  it("is none without a folder on disk", () => {
    expect(projectName(info({ name: "Greeting" }))).toBeNull();
    expect(projectName(info({ name: "Greeting", dir: "/p/g", exists: false }))).toBeNull();
    expect(projectName(null)).toBeNull();
  });
});

describe("statusProject (WorkspaceViews.swift statusProject)", () => {
  it("is the host's project for the chat, else the newest job's; empty names count as none", () => {
    expect(statusProject(info({ name: "Greeting", dir: "/p/g" }), "older-job")).toBe("Greeting");
    expect(statusProject(null, " a-hello-script ")).toBe("a-hello-script");
    expect(statusProject(null, "  ")).toBeNull();
    expect(statusProject(null, undefined)).toBeNull();
  });
});
