import { useT } from "@/i18n/i18n";
import { Button } from "@/kit";
import { Group, Page, Row } from "../controls";
import type { PageProps } from "./types";
import { runCommand } from "@/frame/shell";

/** Local projects open their own page (6d's), as today's Open… opens their window. */
export function Projects({ title, summary }: PageProps) {
  const t = useT();
  return (
    <Page title={title} summary={summary}>
      <Group>
        <Row item="projects">
          <Button onClick={() => runCommand("open-page", "projects")}>{t("Open…")}</Button>
        </Row>
      </Group>
    </Page>
  );
}
