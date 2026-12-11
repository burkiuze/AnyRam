import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { App } from "./App";
import { chooseBackend } from "./ipc";
import "./styles.css";

const root = createRoot(document.getElementById("root") as HTMLElement);

void chooseBackend().then((choice) => {
  root.render(
    <StrictMode>
      {choice.backend ? (
        <App backend={choice.backend} />
      ) : (
        <main className="fatal" role="alert">
          <p>{choice.reason}</p>
        </main>
      )}
    </StrictMode>,
  );
});
