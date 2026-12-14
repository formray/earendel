import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import "./index.css";
import { installFocusOnClick } from "./frame/focusOnClick";
import { installShellReceiver } from "./frame/shell";
import "./pages/registered";
import { Root } from "./setup/Root";

installShellReceiver();
installFocusOnClick();

createRoot(document.getElementById("root")!).render(
  <StrictMode>
    <Root />
  </StrictMode>,
);
