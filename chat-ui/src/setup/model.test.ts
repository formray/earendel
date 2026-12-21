import { describe, expect, it } from "vitest";
import { amountText, apply, fail, megabytes, paceText, percentText, remainingText, start, type Setup, type SetupEvent } from "./model";

const states = (s: Setup) => s.steps.map((x) => x.state);
/** An `EARENDEL_MODEL` line as setup-runner forwards it (stage defaults to models). */
const model = (json: string): SetupEvent => ({ stage: "models", ...(JSON.parse(json) as SetupEvent) });

describe("the five steps (SetupCheck.steps)", () => {
  it("follow the setup's stages, keep a warning, and close on ready", () => {
    let s = start("it");
    expect(s.steps.map((x) => x.id)).toEqual(["mac", "engine", "models", "chat", "search"]);
    expect(states(s)).toEqual(["waiting", "waiting", "waiting", "waiting", "waiting"]);
    s = apply(s, { stage: "check", phase: "active", message: "Controllo questo Mac." }, 0);
    s = apply(s, { stage: "docker", phase: "active", message: "Servizi locali nel pacchetto: nessun Docker." }, 1);
    expect(states(s)).toEqual(["active", "waiting", "waiting", "waiting", "waiting"]);
    s = apply(s, { stage: "ollama", phase: "active", message: "Preparo il motore dei modelli." }, 2);
    expect(states(s)).toEqual(["done", "active", "waiting", "waiting", "waiting"]);
    s = apply(s, model(`{"phase": "ready", "message": "Arc Heavy e Arc Light pronti.", "detail": "", "percent": 100}`), 3);
    expect(states(s)).toEqual(["done", "done", "done", "waiting", "waiting"]);
    expect(s.download).toBeNull();
    s = apply(s, { stage: "chat", phase: "active", message: "Avvio la chat." }, 4);
    s = apply(s, { stage: "search", phase: "warning", message: "Ricerca web non disponibile adesso.", detail: "La chat funziona. Riprovo al prossimo avvio." }, 5);
    expect(states(s)).toEqual(["done", "done", "done", "done", "warning"]);
    s = apply(s, { stage: "ready", phase: "active", message: "Earendel è pronto." }, 6);
    expect(states(s)).toEqual(["done", "done", "done", "done", "warning"]);
    expect(s.ready).toBe(true);
    expect(s.heading).toBe("Earendel è pronto.");
    expect(s.detail).toBe("Apro la finestra di lavoro.");
  });

  it("start with their own words, and an unknown stage only changes the detail", () => {
    let s = start("en");
    expect([s.heading, s.detail]).toEqual(["Let’s set up Earendel.", "Checking this Mac."]);
    s = apply(s, { stage: "elsewhere", message: "Preparo i servizi locali." }, 0);
    expect(states(s)).toEqual(["waiting", "waiting", "waiting", "waiting", "waiting"]);
    expect([s.heading, s.detail]).toEqual(["Let’s set up Earendel.", "Preparing the local services."]);
  });
});

describe("a download (SetupCheck.download)", () => {
  it("shows bytes, a percentage from them, and the speed measured here", () => {
    let s = start("it");
    s = apply(s, model(`{"phase": "downloading", "message": "Scarico Arc Light…", "detail": "Arc Light: 3200 / 6550 MB", "percent": 48.9, "model": "qwen3.5:9b", "label": "Arc Light", "done_bytes": 3200000000, "total_bytes": 6550000000}`), 100);
    const a = s.download!;
    expect(s.heading).toBe("Scarico Arc Light…");
    expect(amountText("it", a)).toBe("Arc Light · 3.200 di 6.550 MB");
    expect(percentText(a)).toBe("48%");
    expect(paceText("it", a)).toBe("");
    s = apply(s, model(`{"phase": "downloading", "message": "Scarico Arc Light…", "detail": "", "percent": 49.5, "model": "qwen3.5:9b", "label": "Arc Light", "done_bytes": 3250000000, "total_bytes": 6550000000}`), 102.5);
    const b = s.download!;
    expect(b.rate).toBe(20_000_000);
    expect(paceText("it", b)).toBe("20,0 MB/s · circa 3 min");
    expect(paceText("en", b)).toBe("20.0 MB/s · about 3 min");
    expect(amountText("en", b)).toBe("Arc Light · 3,250 of 6,550 MB");
  });

  it("hides the bar while verifying or loading, and a new model measures its own speed", () => {
    let s = start("it");
    s = apply(s, model(`{"phase": "downloading", "message": "Scarico Arc Light…", "detail": "", "percent": 48.9, "label": "Arc Light", "done_bytes": 3200000000, "total_bytes": 6550000000}`), 100);
    s = apply(s, model(`{"phase": "downloading", "message": "Scarico Arc Light…", "detail": "Verifica e installazione dei file scaricati…", "percent": null}`), 110);
    expect(s.download).toBeNull();
    expect(s.detail).toBe("Verifica e installazione dei file scaricati…");
    s = apply(s, model(`{"phase": "downloading", "message": "Scarico Arc Heavy…", "detail": "", "percent": 1.0, "model": "qwen3.6:35b-coding", "label": "Arc Heavy", "done_bytes": 230000000, "total_bytes": 23000000000}`), 120);
    expect(s.download?.name).toBe("Arc Heavy");
    expect(s.download?.rate).toBeUndefined();
    s = apply(s, model(`{"phase": "loading", "message": "Carico Arc Heavy in memoria…", "detail": "Lo carico e controllo che risponda a una domanda breve.", "percent": null}`), 130);
    expect(s.download).toBeNull();
  });

  it("reads the older lines: a percentage and «x / y GB»", () => {
    const s = apply(start("it"), model(`{"phase": "downloading", "message": "Scarico Arc Medium…", "detail": "Parte corrente: 8,24 / 17,74 GB", "percent": 46.4}`), 140);
    expect(amountText("it", s.download!)).toBe("Arc Medium · 8.240 di 17.740 MB");
  });

  it("a resume read back from the disk is not the network's speed", () => {
    let s = apply(start("it"), model(`{"phase": "downloading", "message": "Scarico Arc Light…", "label": "Arc Light", "done_bytes": 3000000000, "total_bytes": 6550000000}`), 10);
    expect(s.download?.resumedFrom).toBe(3_000_000_000);
    s = apply(s, model(`{"phase": "downloading", "message": "Scarico Arc Light…", "label": "Arc Light", "done_bytes": 3010000000, "total_bytes": 6550000000}`), 12.5);
    expect(s.download?.resumedFrom).toBe(3_000_000_000);
    expect(s.download?.rate).toBe(4_000_000);
    // More than 500 MB within a second: the partial file, measured again from there.
    s = apply(s, model(`{"phase": "downloading", "message": "Scarico Arc Light…", "label": "Arc Light", "done_bytes": 3600000000, "total_bytes": 6550000000}`), 12.9);
    expect(s.download?.resumedFrom).toBe(3_600_000_000);
    expect(s.download?.rate).toBeUndefined();
  });

  it("words the time left, the size and a slow speed", () => {
    expect(remainingText("it", 30)).toBe("meno di un minuto");
    expect(remainingText("it", 7200)).toBe("circa 2 h");
    expect(remainingText("it", 4000)).toBe("circa 1 h 7 min");
    expect(remainingText("en", 4000)).toBe("about 1 h 7 min");
    expect(megabytes("it", 999_999)).toBe("0");
    expect(megabytes("it", 17_740_000_000)).toBe("17.740");
    expect(megabytes("en", 17_740_000_000)).toBe("17,740");
    expect(megabytes("it", 1e100)).toBe("—");
    expect(remainingText("it", 1e100)).toBe("—");
    expect(paceText("it", { name: "x", rate: 400_000 })).toBe("400 KB/s");
  });
});

describe("a failure (SetupCheck.errors)", () => {
  it("the engine's detail is the error, the heading says it stopped, and the exit keeps it", () => {
    let e = apply(start("it"), model(`{"phase": "downloading", "message": "Scarico Arc Light…", "detail": "", "percent": 10, "label": "Arc Light", "done_bytes": 655000000, "total_bytes": 6550000000}`), 0);
    e = apply(e, model(`{"phase": "error", "message": "Preparazione dei modelli interrotta.", "detail": "Download di Arc Light non riuscito: registry.ollama.ai non raggiungibile (timeout). Controlla la connessione a internet e premi Riprova: i dati già scaricati vengono riutilizzati.", "percent": null}`), 1);
    expect(states(e)).toEqual(["done", "done", "failed", "waiting", "waiting"]);
    expect(e.error).toMatch(/^Download di Arc Light non riuscito/);
    expect(e.heading).toBe("Preparazione interrotta.");
    expect(e.download).toBeNull();
    e = fail(e);
    expect(e.error).toMatch(/^Download di Arc Light/);
  });

  it("setup's own failure carries only a message; without one the step is named", () => {
    let x = apply(start("it"), { stage: "ollama", phase: "active", message: "Preparo il motore dei modelli." }, 0);
    x = apply(x, { stage: "ollama", phase: "error", message: "Il motore integrato non risponde. Il registro è in Application Support/Earendel/engine.log." }, 1);
    expect(states(x)).toEqual(["done", "failed", "waiting", "waiting", "waiting"]);
    expect(x.error).toBe("Il motore integrato non risponde. Il registro è in Application Support/Earendel/engine.log.");
    const y = fail(apply(start("it"), { stage: "chat", phase: "active", message: "Avvio la chat." }, 0));
    expect(y.error).toBe("Non ho completato il passo «La tua chat». Puoi riprovare: quello che è già scaricato resta.");
    expect(fail(apply(start("en"), { stage: "chat", phase: "active" }, 0)).error).toBe("I did not complete the step “Your chat”. You can try again: what is already downloaded stays.");
  });

  it("an English screen shows the Italian lines in English", () => {
    const s = apply(start("en"), { stage: "ollama", phase: "error", message: "Il motore integrato non risponde. Il registro è in Application Support/Earendel/engine.log." }, 0);
    expect(s.error).toBe("The built-in engine does not respond. Its log is in Application Support/Earendel/engine.log.");
    expect(s.heading).toBe("Setup stopped.");
  });
});

it("uses the level when setup has only a caller id", () => {
  const s = apply(start("it"), model('{"phase":"downloading","model":"qwen3.5:9b","percent":10}'), 1);
  expect(s.download?.name).toBe("Arc Light");
});
