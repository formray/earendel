import { act, render, screen } from "@testing-library/react";
import { expect, it } from "vitest";
import { Toast } from "./Toast";
import { useStore } from "@/state/store";

it("reports the native download result, including a failed destination", () => {
  useStore.setState({ toast: undefined });
  const result = (success: boolean) => {
    act(() => {
      window.dispatchEvent(new CustomEvent("earendel:download", { detail: { success } }));
    });
    return screen.getByRole("alert").textContent;
  };
  const page = render(<Toast />);
  expect(result(false)).toBe("Download failed");
  expect(result(true)).toBe("Saved in Downloads");
  page.unmount();
  useStore.setState({ toast: undefined });
});
