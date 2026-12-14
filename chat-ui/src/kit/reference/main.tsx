import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import "@/index.css";
import { Reference } from "./Reference";

// Development only (served at /kit.html by the dev server, not part of the build): every shared
// component and token on one page, in light and dark, for the areas that build on them.
createRoot(document.getElementById("root")!).render(
  <StrictMode>
    <Reference />
  </StrictMode>,
);
