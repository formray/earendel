import { registerPage } from "@/pages/route";
import { ProjectsPage } from "./ProjectsPage";

// Today's Projects window, shown in the app's page area at `#/projects`: Settings › Projects › Open… and the
// status bar's project menu («Open Projects») send `open-page projects`.
registerPage("projects", ProjectsPage);
