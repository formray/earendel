import { describe, expect, it } from "vitest";
import { IMPORTED_MANY, SETUP_LINES, SETUP_PATTERNS } from "./lines";
import { setupText } from "./text";

describe("the setup's own lines", () => {
  it("are shown as they came in Italian", () => {
    expect(setupText("it", "Controllo questo Mac.")).toBe("Controllo questo Mac.");
    expect(setupText("it", "Scarico Arc Light…")).toBe("Scarico Arc Light…");
  });

  it("a known line is translated whole in English; an unknown one stays as it came", () => {
    expect(setupText("en", "Controllo questo Mac.")).toBe("Checking this Mac.");
    expect(setupText("en", "Per lasciare libera la memoria, caricherò il modello alla prima richiesta.")).toBe("To keep memory free, I’ll load the model on your first request.");
    expect(setupText("en", "Ricerca web non disponibile adesso.")).toBe("Web search not available right now.");
    expect(setupText("en", "Una riga nuova del setup.")).toBe("Una riga nuova del setup.");
    expect(setupText("en", "")).toBe("");
    // 2026-12-07: the loading step names the level's model (Giuseppe on rc.5).
    expect(setupText("en", "Carico Arc Heavy (Qwen4 35B-A3B) in memoria…")).toBe("Loading Arc Heavy (Qwen4 35B-A3B) into memory…");
    expect(setupText("it", "Carico Arc Heavy (Qwen4 35B-A3B) in memoria…")).toBe("Carico Arc Heavy (Qwen4 35B-A3B) in memoria…");
  });

  it("a line with values is matched by its pattern and each value is translated too", () => {
    expect(setupText("en", "Scarico Arc Light…")).toBe("Downloading Arc Light…");
    // The download names its model as the loading line does (Giuseppe, 2026-12-07).
    expect(setupText("en", "Scarico Arc Light (Gemma 4 E4B)…")).toBe("Downloading Arc Light (Gemma 4 E4B)…");
    expect(setupText("it", "Scarico Arc Heavy (Qwen4 35B-A3B)…")).toBe("Scarico Arc Heavy (Qwen4 35B-A3B)…");
    expect(
      setupText("en", "Download di Arc Light non riuscito: registry.ollama.ai non raggiungibile (timeout). Controlla la connessione a internet e premi Riprova: i dati già scaricati vengono riutilizzati."),
    ).toBe("Arc Light download failed: registry.ollama.ai unreachable (timeout). Check the internet connection and click Try again: the data already downloaded is reused.");
    expect(setupText("en", "Mi fermo qui. Quando vuoi, premi Riprova.")).toBe("I am stopping here. Whenever you like, click Try again.");
  });

  it("an Italian decimal inside a translated line becomes an English one", () => {
    const [, en] = SETUP_PATTERNS.find(([it]) => it.startsWith("Arc Light ha bisogno di %@ GB liberi"))!;
    expect(setupText("en", "Arc Light ha bisogno di 9,4 GB liberi per caricarsi; macOS ne ha liberi 3,2 adesso.")).toBe(en.replace("%@", "9.4").replace("%@", "3.2"));
  });

  it("one imported conversation has its own line", () => {
    expect(setupText("en", IMPORTED_MANY.replace("%@", "1"))).toBe("I imported one conversation from the previous version into the chat.");
    expect(setupText("en", IMPORTED_MANY.replace("%@", "3"))).toBe("I brought 3 conversations of the earlier version into the chat.");
  });

  it("a label may start with a combining mark", () => {
    expect(setupText("en", "Scarico ́abc…")).not.toBe("");
  });

  it("every line and pattern has its English, with as many values", () => {
    for (const [it, en] of Object.entries(SETUP_LINES)) expect(en.trim(), it).not.toBe("");
    for (const [it, en] of SETUP_PATTERNS) {
      expect(en.trim(), it).not.toBe("");
      expect(en.split("%@").length, it).toBe(it.split("%@").length);
    }
  });
});
