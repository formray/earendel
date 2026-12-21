import { describe, expect, it } from "vitest";
import { detail, failed, heartbeat, receive, reset, shown, type Screen } from "./screen";

const setup = (json: string) => `EARENDEL_SETUP ${json}`;
const model = (json: string) => `EARENDEL_MODEL ${json}`;
const LIGHT = model(`{"stage": "models", "phase": "downloading", "message": "Scarico Arc Light…", "detail": "Arc Light: 3200 / 6550 MB", "percent": 48.9, "model": "qwen3.5:9b", "label": "Arc Light", "done_bytes": 3200000000, "total_bytes": 6550000000}`);

function run(lang: "en" | "it", lines: string[], at = 0): Screen {
  let s = reset(lang);
  lines.forEach((l, i) => (s = receive(s, l, at + i)));
  return s;
}

describe("the setup screen (SetupView, SetupViewCheck)", () => {
  it("starts waiting, with the quit hint (no download yet: Giuseppe, 2026-12-10)", () => {
    const v = shown(reset("it"));
    expect(v.eyebrow).toBe("PREPARAZIONE · 1 DI 5");
    expect(v.headline).toBe("Prepariamo Earendel.");
    expect(v.amount).toBe("Controllo questo Mac.");
    expect(v.time).toBe("Avvio in corso…");
    expect(v.hint).toBe("Puoi chiudere l’app: alla prossima apertura la preparazione riparte e tiene quello che è già scaricato.");
    expect(v.meter).toBeNull();
    expect(v.retry).toBe(false);
  });

  it("shows a download with its step, bytes, percentage and meter", () => {
    const v = shown(run("it", [setup(`{"stage": "ollama", "phase": "active", "message": "Preparo il motore dei modelli."}`), LIGHT]));
    expect(v.eyebrow).toBe("PREPARAZIONE · 3 DI 5");
    expect(v.amount).toBe("Arc Light · 3.200 di 6.550 MB");
    expect(v.meter).toMatchObject({ percent: "48%", pace: "Riprendo da 3.200 MB già scaricati…", label: "Download di Arc Light", value: "48 per cento" });
    expect(v.meter?.fraction).toBeCloseTo(0.4885, 3);
  });

  it("a fresh download measures its speed; a resume says where it resumes from", () => {
    const fresh = shown(run("en", [model(`{"stage": "models", "phase": "downloading", "message": "Scarico Arc Light…", "label": "Arc Light", "done_bytes": 1000000, "total_bytes": 6550000000}`)]));
    expect(fresh.meter?.pace).toBe("Measuring the speed…");
    const resumed = shown(run("en", [model(`{"stage": "models", "phase": "downloading", "message": "Scarico Arc Light…", "label": "Arc Light", "done_bytes": 3000000000, "total_bytes": 6550000000}`)]));
    expect(resumed.meter?.pace).toBe("Resuming from 3,000 MB already downloaded…");
  });

  it("an error shows its words with Try again; the exit keeps them and names how to go on", () => {
    let s = run("it", [LIGHT, setup(`{"stage": "models", "phase": "error", "message": "Preparazione dei modelli interrotta.", "detail": "Download di Arc Light non riuscito. Premi Riprova.", "percent": null}`)]);
    let v = shown(s);
    expect(v.eyebrow).toBe("SERVE UN NUOVO TENTATIVO");
    expect(v.failed).toBe(true);
    expect(v.headline).toBe("Preparazione interrotta.");
    expect(v.amount).toBe("Download di Arc Light non riuscito. Premi Riprova.");
    expect(v.meter).toBeNull();
    expect(v.retry).toBe(true);
    s = failed(s);
    v = shown(s);
    expect(v.amount).toBe("Download di Arc Light non riuscito. Premi Riprova.");
    expect(v.hint).toBe("Puoi riprovare senza perdere i componenti già scaricati.");
    expect(s.setup.steps.map((x) => x.state)).toEqual(["done", "done", "failed", "waiting", "waiting"]);
  });

  it("the heartbeat counts the time, and says when nothing moves", () => {
    let s = run("en", [LIGHT]);
    s = heartbeat(s, 164, 0);
    expect(shown(s).time).toBe("Time elapsed 2:44");
    s = heartbeat(s, 180, 16);
    expect(shown(s).meter?.pace).toBe("Stalled for 16 s");
    s = heartbeat(s, 200, 31);
    expect(shown(s).time).toBe("Time elapsed 3:20 · no update for 31 s");
    expect(shown(s).hint).toBe("The download has not moved for 31 s. Check the internet connection: it resumes from here once it is back.");
    // The next byte: moving again, the resume hint is back.
    s = receive(s, LIGHT.replace("3200000000,", "3300000000,"), 201);
    expect(shown(s).meter?.pace).not.toMatch(/^Stalled/);
    expect(shown(s).hint).toBe("You can quit the app: the next time it opens, the download resumes where it stopped.");
  });

  it("a quiet step without a download asks about a macOS request; a failure freezes the time", () => {
    let s = heartbeat(run("it", [setup(`{"stage": "chat", "phase": "active", "message": "Avvio la chat."}`)]), 75, 40);
    expect(shown(s).hint).toBe("Sto ancora lavorando. Se macOS mostra una richiesta, completala per proseguire.");
    s = heartbeat(failed(s), 90, 0);
    expect(shown(s).time).toBe("Tempo trascorso 1:15 · nessun aggiornamento da 40 s");
  });

  it("a diagnostic report fails the screen and is offered; its hint stays", () => {
    let s = run("it", [setup(`{"stage": "chat", "phase": "active", "message": "Avvio la chat."}`), `EARENDEL_DIAGNOSTIC {"path": "/x/report.zip"}`]);
    expect(s.report).toEqual({ path: "/x/report.zip", uncompressed: false });
    expect(shown(s).retry).toBe(true);
    expect(shown(s).hint).toBe("Ho salvato un rapporto diagnostico. Mostra rapporto lo apre nel Finder: puoi inviarcelo se vuoi.");
    expect(shown(s).amount).toBe("Non ho completato il passo «La tua chat». Puoi riprovare: quello che è già scaricato resta.");
    s = receive(s, `EARENDEL_DIAGNOSTIC {"path": "/x/log.txt", "uncompressed": true}`, 1);
    expect(shown(failed(s)).hint).toBe("Il registro diagnostico è salvato. Mostra rapporto lo apre nel Finder.");
  });

  it("keeps the last 150 technical lines, in the screen's language; a line that is not an event is one of them", () => {
    let s = reset("en");
    for (let i = 0; i < 160; i++) s = detail(s, `riga ${i}`);
    expect(s.lines).toHaveLength(150);
    expect(s.lines[0]).toBe("riga 10");
    s = receive(s, `EARENDEL_DETAIL {"text": "Controllo questo Mac."}`, 0);
    s = receive(s, "plain output", 0);
    expect(s.lines.slice(-2)).toEqual(["Checking this Mac.", "plain output"]);
  });

  it("the run's end: a code other than 0 fails the screen and keeps the setup's own words", () => {
    let s = run("en", [setup(`{"stage": "chat", "phase": "active", "message": "Avvio la chat."}`), ":exit 0"]);
    expect(shown(s).retry).toBe(false);
    expect(s.lines.at(-1)).toBe("Setup ended with code 0.");
    s = receive(run("en", [setup(`{"stage": "chat", "phase": "active", "message": "Avvio la chat."}`)]), ":exit 3", 1);
    expect(shown(s).retry).toBe(true);
    expect(shown(s).amount).toBe("I did not complete the step “Your chat”. You can try again: what is already downloaded stays.");
    s = run("it", [LIGHT, setup(`{"stage": "models", "phase": "error", "detail": "Spazio su disco esaurito."}`), ":exit 1"]);
    expect(shown(s).amount).toBe("Spazio su disco esaurito.");
  });

  it("the shell's wait for the host: technical lines while it waits, a failure when it gives up", () => {
    let s = run("en", [setup(`{"stage": "ready", "phase": "active"}`), ":exit 0", `EARENDEL_SHELL {"state": "host-down"}`, `EARENDEL_SHELL {"state": "waiting", "reason": "loading the model"}`]);
    expect(s.lines.slice(-2)).toEqual(["The host is not running yet.", "The host is getting ready: loading the model"]);
    expect(shown(s).retry).toBe(false);
    s = receive(s, `EARENDEL_SHELL {"state": "gave-up", "reason": "The host did not answer in 2 minutes."}`, 9);
    expect(shown(s).retry).toBe(true);
    expect(shown(s).amount).toBe("The host did not answer in 2 minutes.");
  });

  it("the host's reason names, when the host answers waiting just before the chat opens, read as words", () => {
    const s = run("en", [`EARENDEL_SHELL {"state": "waiting", "reason": "no_chat_model"}`, `EARENDEL_SHELL {"state": "waiting", "reason": "engine_unreachable, setup_running"}`]);
    expect(s.lines).toEqual([
      "The host is getting ready: no chat model is ready yet",
      "The host is getting ready: the model engine is not running yet; setup is still running",
    ]);
    expect(run("it", [`EARENDEL_SHELL {"state": "waiting", "reason": "no_chat_model"}`]).lines).toEqual(["Il servizio locale si sta preparando: nessun modello di chat è ancora pronto"]);
  });

  it("keeps the completed stage number while waiting for the next event", () => {
    const s = receive(reset("en"), 'EARENDEL_SETUP {"stage":"models","phase":"done","message":"Ready"}', 1);
    expect(shown(s).eyebrow).toBe("SETUP · 3 OF 5");
  });

  it("ready closes every step", () => {
    const v = shown(run("en", [setup(`{"stage": "search", "phase": "done"}`), setup(`{"stage": "ready", "phase": "active", "message": "Earendel è pronto."}`)]));
    expect(v.eyebrow).toBe("READY");
    expect(v.headline).toBe("Earendel is ready.");
    expect(v.amount).toBe("Opening the work window.");
  });

  it("says each step as a list item would: position, name and state", () => {
    const s = run("it", [LIGHT, setup(`{"stage": "models", "phase": "error", "detail": "x"}`)]);
    expect(shown(s).steps.map((x) => x.label)).toEqual([
      "Passo 1 di 5, Questo Mac: fatto",
      "Passo 2 di 5, Motore AI: fatto",
      "Passo 3 di 5, Modelli: interrotto",
      "Passo 4 di 5, La tua chat: da fare",
      "Passo 5 di 5, Ricerca web: da fare",
    ]);
  });
});
