import type { Lang } from "@/i18n/i18n";

// Keep the two versions together so the task and its independent check stay in sync.
export type ExampleMode = "light" | "medium" | "heavy" | "team" | "cloud";
type Text = Record<Lang, string>;
export type Example = {
  id: string;
  summary: Text;
  title: Text;
  prompt: Text;
  check: Text;
  blender?: boolean;
};
export const examples: Record<ExampleMode, Example[]> = {
  light: [
    {
      id: "festival",
      summary: {
        en: "A CSV schedule that flags overlapping performances.",
        it: "Una scaletta CSV che segnala gli orari sovrapposti.",
      },
      title: {
        en: "Festival at dusk",
        it: "Festival al tramonto",
      },
      prompt: {
        en: "Create a downloadable CSV of the confirmed acts. Give the stage, start, end and duration in minutes, sorted by start time. Flag overlaps on the same stage and report their length. Work on this Mac without web search.\n\nLineup\nPier 18:40, 35 min, confirmed\nHill 18:30, 60 min, confirmed\nPier 19:05, 25 min, confirmed\nHill 19:10, 30 min, cancelled\nPier 19:30, 15 min, confirmed",
        it: "Crea un CSV scaricabile con le esibizioni confermate. Indica palco, inizio, fine e durata in minuti, in ordine di inizio. Segnala le sovrapposizioni sullo stesso palco e la loro durata. Lavora sul Mac senza ricerche web.\n\nScaletta\nMolo 18:40, 35 min, confermato\nCollina 18:30, 60 min, confermato\nMolo 19:05, 25 min, confermato\nCollina 19:10, 30 min, annullato\nMolo 19:30, 15 min, confermato",
      },
      check: {
        en: "Four rows. Only the Pier overlaps, for 10 minutes.",
        it: "Quattro righe. Solo al Molo c’è una sovrapposizione di 10 minuti.",
      },
    },
    {
      id: "planetarium",
      summary: {
        en: "An interactive sky with three stories to discover.",
        it: "Un cielo interattivo con tre storie da scoprire.",
      },
      title: {
        en: "A pocket planetarium",
        it: "Un planetario tascabile",
      },
      prompt: {
        en: "Make a single downloadable HTML file that shows a night sky with three invented constellations. Draw the stars and connecting lines in SVG. Give each constellation a name and a two-line legend. Let me select it with the keyboard to reveal its story. Use only inline code and no network requests.",
        it: "Crea un unico file HTML scaricabile con un cielo notturno e tre costellazioni inventate. Disegna in SVG stelle e linee. Dai a ciascuna un nome e una leggenda di due righe. Fammi selezionare ogni costellazione da tastiera per scoprirne la storia. Inserisci tutto nel file, senza richieste di rete.",
      },
      check: {
        en: "Tab and Enter reveal three different stories.",
        it: "Con Tab e Invio puoi leggere tre storie diverse.",
      },
    },
    {
      id: "postcards",
      summary: {
        en: "Three short travel stories on a printable page.",
        it: "Tre brevi racconti di viaggio su una pagina da stampare.",
      },
      title: {
        en: "Postcards from an island",
        it: "Cartoline da un’isola",
      },
      prompt: {
        en: "Make a downloadable HTML page of three postcards from an imaginary island. Tell one story in three moments, with a red bicycle at dawn, a broken bell at noon and a ferry at dusk. Give each card a small SVG illustration, a time stamp and a message of at most 35 words. Fit all three on one A4 page. Work on this Mac with no web requests.",
        it: "Crea una pagina HTML scaricabile con tre cartoline da un’isola inventata. Racconta un unico viaggio in tre momenti, con una bici rossa all’alba, una campanella rotta a mezzogiorno e un traghetto al tramonto. Dai a ogni cartolina un piccolo disegno SVG, un orario e un messaggio di massimo 35 parole. Fai stare tutto in una pagina A4. Lavora sul Mac senza usare il web.",
      },
      check: {
        en: "Print preview should show all three scenes on one page, from the bike to the ferry.",
        it: "Nell’anteprima di stampa dovresti vedere tutte e tre le scene su una pagina, dalla bici al traghetto.",
      },
    },
    {
      id: "pantry",
      summary: {
        en: "A shopping list for six that uses your pantry first.",
        it: "La spesa per sei persone, tolto ciò che hai già.",
      },
      title: {
        en: "Dinner from the pantry",
        it: "Una cena con ciò che hai",
      },
      prompt: {
        en: "Scale a recipe for four to six guests. Four servings need 320 g of rice, 200 g of peas, 1,000 ml of stock and 40 g of cheese. I have 300 g of rice, 350 g of peas, 800 ml of stock and no cheese. On this Mac create a downloadable CSV with ingredient, unit, required, in stock and missing. Round no quantities. In chat list only what to buy.",
        it: "Adatta una ricetta da quattro a sei persone. Per quattro servono 320 g di riso, 200 g di piselli, 1.000 ml di brodo e 40 g di formaggio. Ho 300 g di riso, 350 g di piselli, 800 ml di brodo e niente formaggio. Crea sul Mac un CSV scaricabile con ingrediente, unità, quantità necessaria, disponibile e mancante. Mantieni i valori esatti. In chat elenca solo cosa comprare.",
      },
      check: {
        en: "Buy 180 g of rice, 700 ml of stock and 60 g of cheese. You have 50 g of peas left over.",
        it: "Compra 180 g di riso, 700 ml di brodo e 60 g di formaggio. Avanzano 50 g di piselli.",
      },
    },
    {
      id: "fossils",
      summary: {
        en: "A miniature museum with a timeline and a quiz.",
        it: "Un piccolo museo con linea del tempo e quiz.",
      },
      title: {
        en: "Fossils under glass",
        it: "Fossili in vetrina",
      },
      prompt: {
        en: "Create a downloadable offline HTML exhibit for children from these fictional finds. A shell is 12 million years old, a leaf 85 million, a footprint 120 million and a tooth 34 million. Draw each in SVG and arrange them from oldest to newest on a timeline. Add a quiz about which came first, with a button to reveal the answer. Use only these data.",
        it: "Crea una mostra per bambini in un file HTML scaricabile e consultabile offline. Usa questi reperti immaginari. Una conchiglia ha 12 milioni di anni, una foglia 85 milioni, un’impronta 120 milioni e un dente 34 milioni. Disegnali in SVG e ordinali dal più antico al più recente su una linea del tempo. Aggiungi un quiz su quale reperto è più antico con un pulsante per svelare la risposta. Usa solo questi dati.",
      },
      check: {
        en: "The footprint comes first, then the leaf, tooth and shell. Check that the quiz agrees.",
        it: "L’ordine è impronta, foglia, dente e conchiglia. Verifica che il quiz dia lo stesso risultato.",
      },
    },
    {
      id: "origami",
      summary: {
        en: "A two-colour poster with a hidden word in its poem.",
        it: "Una poesia nasconde una parola in un poster a due colori.",
      },
      title: {
        en: "A paper crane",
        it: "Una gru di carta",
      },
      prompt: {
        en: "Design a downloadable HTML poster on this Mac. Draw a folded paper crane from simple SVG triangles, using only indigo and coral on white. Beside it, write a five-line acrostic about taking flight. The initials must spell WINGS, one letter per line. Keep each line under eight words. Embed everything in the file.",
        it: "Progetta sul Mac un poster HTML scaricabile. Disegna una gru di carta piegata con triangoli SVG, usando solo indaco e corallo su bianco. Accanto scrivi un acrostico di cinque versi sul primo volo. Le iniziali devono comporre ALATA, una lettera per verso. Usa meno di otto parole per verso. Includi tutto nel file.",
      },
      check: {
        en: "Read the initials from top to bottom. They should spell WINGS, with five short lines.",
        it: "Leggi le iniziali dall’alto in basso. I cinque versi devono comporre ALATA.",
      },
    },
  ],
  medium: [
    {
      id: "drums",
      summary: {
        en: "A four-track beat you can edit, play and save.",
        it: "Un ritmo a quattro tracce da comporre e salvare.",
      },
      title: {
        en: "The festival sound desk",
        it: "Il mixer del festival",
      },
      prompt: {
        en: "Build a web app on this Mac that plays a four-track drum loop. Give each track 16 switches, a mute button and a volume slider. Generate sounds with Web Audio after I press Play. Include a moving playhead, a tempo control and a pattern that survives reopening. Use no external files or services. Show me how to try it.",
        it: "Crea su questo Mac una web app per comporre un ritmo con quattro tracce di batteria. Ogni traccia ha 16 passi, un tasto per silenziarla e un volume. Genera i suoni con Web Audio dopo che premo Play. Aggiungi un cursore che segue il ritmo, controllo del tempo e salvataggio locale del pattern. Usa solo risorse locali. Mostrami come provarla.",
      },
      check: {
        en: "Mute a track, change the beat and reopen the page to check the pattern.",
        it: "Silenzia una traccia, cambia il ritmo e riapri la pagina per ritrovare il pattern.",
      },
    },
    {
      id: "trains",
      summary: {
        en: "A live board that spots tight connections at midnight.",
        it: "Un tabellone che segnala i cambi a rischio a mezzanotte.",
      },
      title: {
        en: "The last train home",
        it: "L’ultimo treno",
      },
      prompt: {
        en: "Build an offline departure board in HTML, CSS and JavaScript for a fictional station. Include a clock I can adjust and a delay control per train. Show the next departures in order, even across midnight, and highlight missed connections with less than 8 minutes to change. Add a test for a 23:56 arrival and a 00:03 departure. Use local tools only.",
        it: "Crea un tabellone ferroviario offline in HTML, CSS e JavaScript per una stazione immaginaria. Aggiungi un orologio regolabile e un controllo del ritardo per ogni treno. Ordina le prossime partenze anche a cavallo della mezzanotte. Evidenzia le coincidenze con meno di 8 minuti per cambiare. Prova un arrivo alle 23:56 e una partenza alle 00:03. Usa solo strumenti locali.",
      },
      check: {
        en: "A seven-minute transfer is too short. Delaying departure by one minute fixes it.",
        it: "Sette minuti sono pochi. Ritardando la partenza di un minuto la coincidenza torna valida.",
      },
    },
    {
      id: "tides",
      summary: {
        en: "A moving tide chart shows when a path emerges.",
        it: "Un grafico mostra quando la strada riaffiora.",
      },
      title: {
        en: "The tidal causeway",
        it: "La strada tra le maree",
      },
      prompt: {
        en: "Build an offline browser simulation of a fictional island crossing on this Mac. Model water height in metres as 2 + cos(2πt/12), where t is hours after midnight. The path is visible at or below 2 m. Draw the curve for 24 hours, shade the visible intervals and let me scrub through time to watch the path appear. Label this as a simulation.",
        it: "Crea sul Mac una simulazione offline per browser di una strada verso un’isola inventata. L’altezza dell’acqua in metri è 2 + cos(2πt/12), dove t sono le ore dalla mezzanotte. La strada emerge quando l’acqua è a 2 m o meno. Disegna la curva sulle 24 ore, colora gli intervalli in cui la strada emerge e fammi spostare l’orario per vederla apparire. Indica che si tratta di una simulazione.",
      },
      check: {
        en: "The path is visible from 03:00 to 09:00 and from 15:00 to 21:00, including both endpoints.",
        it: "La strada emerge dalle 03:00 alle 09:00 e dalle 15:00 alle 21:00, estremi inclusi.",
      },
    },
    {
      id: "palette",
      summary: {
        en: "Blend two colours and export five CSS variables.",
        it: "Mescola due colori ed esporta cinque variabili CSS.",
      },
      title: {
        en: "The painter’s palette",
        it: "La tavolozza del pittore",
      },
      prompt: {
        en: "Build a browser tool on this Mac that blends two colours into five evenly spaced swatches, including both endpoints. Interpolate each RGB channel linearly and round halves up. Let me enter hex codes, reverse the row, copy any swatch and download CSS variables for all five. Reject incomplete hex codes. Use no external services.",
        it: "Realizza sul Mac uno strumento per browser che sfumi due colori in cinque campioni equidistanti, estremi inclusi. Interpola linearmente i canali RGB e arrotonda le metà per eccesso. Fammi inserire codici esadecimali, invertire la fila, copiare un colore e scaricare le cinque variabili CSS. Rifiuta codici incompleti. Usa solo risorse locali.",
      },
      check: {
        en: "Blend #000000 with #FFFFFF. The middle swatch must be #808080, even after reversing the row.",
        it: "Mescola #000000 e #FFFFFF. Il campione centrale deve essere #808080 anche dopo aver invertito la fila.",
      },
    },
    {
      id: "bookshelf",
      summary: {
        en: "Track reading progress and pick up where you left off.",
        it: "Segna i progressi e riprendi dall’ultima pagina letta.",
      },
      title: {
        en: "My little library",
        it: "La mia piccola biblioteca",
      },
      prompt: {
        en: "Build a personal reading tracker for the browser on this Mac. Add books by title and page count. Record pages read, filter by reading status and save changes locally. Show total progress as pages read divided by all pages. Include two sample books, 60 of 100 pages and 40 of 300. Prevent negative counts or progress beyond the last page. Use no cloud services.",
        it: "Crea sul Mac una biblioteca personale per browser. Aggiungi libri con titolo e numero di pagine, registra le pagine lette, filtra per stato e conserva i dati in locale. Mostra il progresso complessivo dividendo le pagine lette per le pagine totali. Inserisci due libri di prova, 60 pagine lette su 100 e 40 su 300. Blocca numeri negativi e valori oltre l’ultima pagina. Lavora senza cloud.",
      },
      check: {
        en: "Overall progress starts at 25%. Finish the first book, reopen the page and look for 35%.",
        it: "Il progresso iniziale è 25%. Finisci il primo libro e riapri la pagina. Deve indicare 35%.",
      },
    },
    {
      id: "sundial",
      summary: {
        en: "A shadow that changes with the angle of the sun.",
        it: "Un’ombra che cambia con l’inclinazione del sole.",
      },
      title: {
        en: "A sundial in the garden",
        it: "Una meridiana in giardino",
      },
      prompt: {
        en: "Create an interactive science exhibit for the browser on this Mac. Draw a vertical pole on level ground with its shadow and a ray from the sun. Add sliders for pole height from 1 to 5 m and sun elevation from 5° to 85°. Use shadow length = height / tan(elevation). Show the values to two decimals, rescale the drawing and let me compare two saved positions. Work offline.",
        it: "Crea sul Mac una mostra scientifica interattiva per browser. Disegna un palo verticale su terreno piano con la sua ombra e un raggio di sole. Aggiungi cursori per l’altezza del palo da 1 a 5 m e l’elevazione del sole da 5° a 85°. Calcola l’ombra dividendo l’altezza per la tangente dell’angolo. Mostra due decimali, adatta il disegno e fammi confrontare due posizioni salvate. Lavora offline.",
      },
      check: {
        en: "A 2 m pole casts a 2.00 m shadow at 45° and a 3.46 m shadow at 30°.",
        it: "Un palo di 2 m proietta un’ombra di 2,00 m a 45° e di 3,46 m a 30°.",
      },
    },
  ],
  heavy: [
    {
      id: "lighthouse",
      summary: {
        en: "A three-level rescue game with boats, fog and tides.",
        it: "Tre livelli per salvare le barche tra nebbia e maree.",
      },
      title: {
        en: "Keeper of the lighthouse",
        it: "Il guardiano del faro",
      },
      prompt: {
        en: "Build a playable browser game on this Mac about a lighthouse keeper guiding boats through fog. Use a rotating light beam, drifting boats and rocky islands. Add three increasingly difficult levels, a tide that changes the current and a rescue counter. Draw everything procedurally. Include keyboard controls, pause and restart. Test that a boat can score only once and that motion stops during pause. Work locally without downloads.",
        it: "Crea su questo Mac un gioco per browser in cui il guardiano di un faro guida le barche nella nebbia. Usa un fascio di luce rotante, barche alla deriva e isole rocciose. Crea tre livelli di difficoltà crescente, una marea che cambia la corrente e un contatore dei salvataggi. Disegna tutto da codice. Aggiungi comandi da tastiera, pausa e riavvio. Verifica che una barca dia punti una sola volta e che la pausa fermi il moto. Lavora in locale senza scaricare risorse.",
      },
      check: {
        en: "Pause mid-rescue. The boat should stay still and score just once on arrival.",
        it: "Metti in pausa durante un salvataggio. La barca deve fermarsi e dare un solo punto all’arrivo.",
      },
    },
    {
      id: "refuge",
      summary: {
        en: "A 24-hour simulation of solar power and battery use.",
        it: "Simula una giornata di sole, consumi e batterie.",
      },
      title: {
        en: "Power a mountain refuge",
        it: "Energia in alta quota",
      },
      prompt: {
        en: "Create an interactive simulator for a mountain refuge with a battery, solar panels and essential and optional loads. Use a 24-hour timeline, watts for power and Wh for energy. Add a cloudy-day scenario and graph the charge and unmet demand. Let me export the hours to CSV. Run a test with 600 Wh initially, no sun and a constant 100 W load for 8 hours, with no losses. Work entirely on this Mac.",
        it: "Realizza un simulatore interattivo per un rifugio con batteria, pannelli solari, consumi essenziali e facoltativi. Usa una linea temporale di 24 ore, i watt per la potenza e i Wh per l’energia. Aggiungi una giornata nuvolosa, grafici di carica e domanda insoddisfatta ed esportazione oraria in CSV. Prova una carica iniziale di 600 Wh, niente sole e un consumo costante di 100 W per 8 ore, senza perdite. Lavora solo sul Mac.",
      },
      check: {
        en: "The battery runs out after 6 hours. Unmet demand totals 200 Wh.",
        it: "La batteria si esaurisce dopo 6 ore. Restano 200 Wh di domanda insoddisfatta.",
      },
    },
    {
      id: "metro",
      summary: {
        en: "A route planner that adapts to closed stations.",
        it: "Un calcolo dei percorsi che aggira le stazioni chiuse.",
      },
      title: {
        en: "The midnight metro",
        it: "La metro di mezzanotte",
      },
      prompt: {
        en: "Create an offline map of a fictional metro on this Mac. Model two-way links in minutes. Red line A–B 3, B–D 6. Blue line A–C 2, C–D 5, D–E 2. Add 4 minutes when changing lines. Let me pick endpoints and close stations. Highlight the fastest route, show its time breakdown and handle unreachable stops. Implement a shortest-path algorithm that tracks the current line. Run tests for a closure and a transfer.",
        it: "Crea sul Mac una mappa offline di una metro immaginaria con tratte bidirezionali. Linea rossa A–B 3 minuti, B–D 6. Linea blu A–C 2 minuti, C–D 5, D–E 2. Aggiungi 4 minuti per ogni cambio di linea. Fammi scegliere partenza e arrivo e chiudere stazioni. Evidenzia il percorso più rapido, dettaglia i tempi e segnala le mete irraggiungibili. L’algoritmo deve tener conto della linea corrente. Esegui test per una chiusura e un cambio.",
      },
      check: {
        en: "A to E takes 9 minutes via C. Closing C takes it to 15. Closing D as well makes E unreachable.",
        it: "Da A a E via C servono 9 minuti. Chiudendo C ne servono 15. Se chiudi anche D, E è irraggiungibile.",
      },
    },
    {
      id: "reef",
      summary: {
        en: "An animated reef with a replayable fish count.",
        it: "Una barriera animata per contare i pesci e rivederli.",
      },
      title: {
        en: "Life on the reef",
        it: "Vita sulla barriera",
      },
      prompt: {
        en: "Build a browser aquarium entirely on this Mac. Draw procedural coral and animate a school of 24 fish in a tank divided into four zones. Let me add a current and adjust schooling. Use a fixed simulation step and a visible random seed. Plot the count in each zone over time. Add pause, single-step and replay from the same seed. Test that fish on a boundary count once and replay reproduces the first 120 steps. Use no external assets.",
        it: "Crea sul Mac un acquario per browser. Genera coralli da codice e anima un banco di 24 pesci in una vasca divisa in quattro zone. Fammi regolare la corrente e la coesione del banco. Usa passi di durata fissa e mostra il seme casuale. Traccia nel tempo il numero di pesci per zona. Aggiungi pausa, avanzamento di un passo e ripetizione dallo stesso seme. Verifica che i pesci sui confini contino una volta e che i primi 120 passi siano riproducibili. Usa solo risorse locali.",
      },
      check: {
        en: "The four counts should always add up to 24. Replay with the same settings and compare the graph at step 120.",
        it: "I quattro conteggi devono sempre sommare 24. Ripeti con gli stessi parametri e confronta il grafico al passo 120.",
      },
    },
    {
      id: "weave",
      summary: {
        en: "Draw one tile to design and export a repeating fabric.",
        it: "Disegna una tessera ed esporta un tessuto a ripetizione.",
      },
      title: {
        en: "The digital loom",
        it: "Il telaio digitale",
      },
      prompt: {
        en: "Build an offline textile designer for the browser. Edit an 8 × 8 tile with a four-colour palette and preview a fabric of 6 × 4 copies. Let me mirror alternate columns of tiles, rotate the original, undo and redo strokes and export the fabric as SVG. Save projects locally as JSON and validate imported files before replacing the current design. Test rotation, undo and a save-and-load round trip on this Mac.",
        it: "Realizza un telaio offline per browser. Fammi disegnare una tessera 8 × 8 con quattro colori e mostra un tessuto di 6 × 4 copie. Permetti di specchiare colonne alterne di tessere, ruotare l’originale, annullare e ripetere i tratti ed esportare il tessuto in SVG. Salva i progetti in JSON sul Mac e convalida i file importati prima di sostituire il disegno. Prova rotazione, annullamento, salvataggio e riapertura.",
      },
      check: {
        en: "One coloured corner on a blank tile produces 24 marks. Four quarter-turns restore their positions.",
        it: "Colora un solo angolo della tessera vuota. Vedrai 24 segni. Ruotala di 90° per quattro volte per tornare al disegno iniziale.",
      },
    },
    {
      id: "rover",
      summary: {
        en: "Plot the least costly path across a Martian crater.",
        it: "Trova la via a minor consumo tra i crateri marziani.",
      },
      title: {
        en: "Mars rover mission",
        it: "Missione su Marte",
      },
      prompt: {
        en: "Create a browser mission planner on this Mac. Draw an editable terrain grid with rocks, sand and plains. A rover moves horizontally or vertically. Entering sand costs 5 units, plains cost 1 and rocks block travel. Find a minimum-energy route and animate it with a battery gauge. Support pausing, undoing terrain edits and recalculating the route. Test a 3 × 3 plain with sand in the centre and the rover crossing the middle row from left to right. Work offline.",
        it: "Crea sul Mac un simulatore per pianificare una missione su Marte nel browser. Disegna una griglia modificabile con rocce, sabbia e pianura. Il rover si sposta in orizzontale o verticale. Entrare nella sabbia costa 5 unità, in pianura 1. Le rocce bloccano il passaggio. Calcola e anima il percorso a minor consumo con indicatore della batteria. Aggiungi pausa, annullamento delle modifiche e ricalcolo. Prova una pianura 3 × 3 con sabbia al centro, partendo da sinistra e arrivando a destra della riga centrale. Lavora offline.",
      },
      check: {
        en: "The detour costs 4 units. The direct crossing costs 6. A battery with only 3 units cannot reach the goal.",
        it: "La deviazione costa 4 unità, il percorso diretto 6. Con sole 3 unità il rover non può arrivare.",
      },
    },
  ],
  team: [
    {
      id: "backstage",
      summary: {
        en: "Two modules check stage clashes and crew overtime.",
        it: "Due moduli per i conflitti di palco e gli straordinari.",
      },
      title: {
        en: "Backstage planner",
        it: "Dietro le quinte",
      },
      prompt: {
        en: "Start a local Python project to plan a concert. Delegate separate modules to two local subagents. One builds schedule.py for stage conflicts. The other builds costs.py for crew overtime past 8 hours at 1.5 times the hourly rate. Give each module its own tests. Integrate both into a command-line report with a demo shift of 10 hours at €20 per hour. Use the Python standard library only. Report which tasks you actually delegated and which tests ran.",
        it: "Avvia un progetto Python sul Mac per organizzare un concerto. Delega due moduli a due sottoagenti locali. Il primo crea orari.py per i conflitti di palco. Il secondo crea costi.py per gli straordinari oltre 8 ore al 150% della tariffa oraria. Affida a ciascuno i test del proprio modulo. Integra i risultati in un riepilogo da terminale con un turno di esempio da 10 ore a 20 € l’ora. Usa solo la libreria standard di Python. Indica cosa hai delegato davvero e quali test sono stati eseguiti.",
      },
      check: {
        en: "Look for separate assignments in Agents and a total of €220 for the shift.",
        it: "Cerca gli incarichi separati in Agenti. Il turno deve costare 220 €.",
      },
    },
    {
      id: "greenhouse",
      summary: {
        en: "Simulated sensors control a virtual watering system.",
        it: "Sensori simulati per regolare l’irrigazione automatica.",
      },
      title: {
        en: "Rescue the greenhouse",
        it: "Salva la serra",
      },
      prompt: {
        en: "Start a project on this Mac for a greenhouse dashboard. Delegate the sensor simulator and its tests to one local subagent. Delegate the irrigation rules and tests to another. Keep the two modules separate. Water below 30% moisture, stop at 45% and never water with an empty tank. Integrate the modules into a dashboard with adjustable inputs and an event log. Use no network or external agents. Show the actual division of work and the test results.",
        it: "Avvia sul Mac un progetto per controllare una serra. Delega a un sottoagente locale il simulatore dei sensori e i relativi test. Affida a un altro le regole di irrigazione con test separati. Avvia l’acqua sotto il 30% di umidità, fermala al 45% e blocca l’avvio a serbatoio vuoto. Integra i due moduli in una pagina con controlli e registro degli eventi. Lavora senza rete né agenti esterni. Mostra chi ha fatto cosa e l’esito dei test.",
      },
      check: {
        en: "At 25% moisture an empty tank must keep the pump off.",
        it: "Con umidità al 25% e serbatoio vuoto la pompa deve restare spenta.",
      },
    },
    {
      id: "bakery",
      summary: {
        en: "Scale a bread recipe and schedule batches in one oven.",
        it: "Calcola le dosi e organizza le infornate di pane.",
      },
      title: {
        en: "The village bakery",
        it: "Il forno del paese",
      },
      prompt: {
        en: "Start a Python project on this Mac with two local subagents and no network. Assign recipe.py to one for dough quantities at 300 g per loaf, 60% water and 2% salt relative to flour. Assign oven.py to the other for batches of four loaves, 25 minutes each and a 5-minute gap between batches. Give each independent module its own tests. Integrate both into a printable schedule for nine loaves starting at 06:00. Report actual assignments and test outcomes.",
        it: "Avvia sul Mac un progetto Python con due sottoagenti locali, senza rete. Affida al primo dosi.py per calcolare 300 g di impasto per pagnotta con acqua al 60% e sale al 2% rispetto alla farina. Affida al secondo forno.py per infornate da quattro pagnotte di 25 minuti, con 5 minuti tra le infornate. Chiedi test distinti per i due moduli indipendenti. Integrali in un piano stampabile per nove pagnotte a partire dalle 06:00. Riporta incarichi effettivi ed esiti dei test.",
      },
      check: {
        en: "Nine loaves require 2.7 kg of dough. The third batch holds one loaf and finishes at 07:25.",
        it: "Servono 2,7 kg di impasto. L’ultima delle tre infornate contiene una sola pagnotta e termina alle 07:25.",
      },
    },
    {
      id: "observatory",
      summary: {
        en: "Plan a night of exposures and estimate storage space.",
        it: "Pianifica una notte di scatti e calcola lo spazio su disco.",
      },
      title: {
        en: "Night at the observatory",
        it: "Una notte all’osservatorio",
      },
      prompt: {
        en: "Create a local Python project for a telescope on this Mac. Give a local subagent the timing module, timing.py, for 12 exposures of 90 seconds with 10 seconds between them. Give another the storage module, storage.py, for 24 MB per exposure on a 300 MB card. Have each run tests for zero, one and several frames. Combine the two independent modules into a report for a 23:50 start, including the end time and remaining space. Use no network. Show the assignments and tests that ran.",
        it: "Crea sul Mac un progetto Python per un telescopio. Affida a un sottoagente locale tempi.py per programmare 12 scatti di 90 secondi con 10 secondi tra gli scatti. Affida a un altro spazio.py per calcolare 24 MB a scatto su una scheda da 300 MB. Ognuno deve eseguire test per zero, uno e più scatti. Integra i due moduli indipendenti in un rapporto con inizio alle 23:50, ora di fine e spazio residuo. Lavora senza rete. Indica incarichi e test eseguiti.",
      },
      check: {
        en: "Only 11 gaps count. The last exposure ends at 00:09:50 and leaves 12 MB free.",
        it: "Gli intervalli sono 11. L’ultimo scatto termina alle 00:09:50 e restano 12 MB liberi.",
      },
    },
    {
      id: "harbor",
      summary: {
        en: "Spot duplicate cargo and test a crane’s lifting limit.",
        it: "Cerca doppioni nel carico e controlla la portata della gru.",
      },
      title: {
        en: "The cargo terminal",
        it: "Il porto merci",
      },
      prompt: {
        en: "Build a JavaScript project on this Mac with two independent modules and no network. Ask one local subagent to write manifest.js to keep the first occurrence of each container ID and flag duplicates. Ask a second to write crane.js to classify loads up to and including 8 tonnes as liftable. Each writes and runs separate tests. Integrate a browser cargo board for A 5 t, B 8 t, A 5 t and C 9 t. Show who did what and which tests ran.",
        it: "Crea sul Mac un progetto JavaScript con due moduli indipendenti, senza rete. Delega a un sottoagente locale registro.js per segnalare i codici dei container duplicati conservando la prima occorrenza. Assegna a un secondo gru.js per accettare carichi fino a 8 tonnellate incluse. Ognuno scrive ed esegue test separati. Integra i moduli in un tabellone per browser con A 5 t, B 8 t, A 5 t e C 9 t. Mostra chi ha fatto cosa e quali test sono stati eseguiti.",
      },
      check: {
        en: "A appears twice. A and B can be lifted separately, a total of 13 tonnes. Only C exceeds the limit.",
        it: "A compare due volte. La gru può sollevare A e B separatamente, per 13 tonnellate complessive. Solo C supera il limite.",
      },
    },
    {
      id: "marathon",
      summary: {
        en: "Turn relay split times into a ranked finish board.",
        it: "Dai tempi di frazione alla classifica della staffetta.",
      },
      title: {
        en: "Relay race",
        it: "La staffetta",
      },
      prompt: {
        en: "Start a Python project on this Mac, using only local resources. Give one local subagent splits.py to parse minutes and seconds and sum three relay legs. Give another ranking.py to rank teams by total seconds, with equal places for ties and incomplete teams outside the ranking. Ask both to test their independent modules. Integrate a scoreboard with Fox 4:20, 4:30, 4:10, Hawk 4:15, 4:25, 4:20 and Lynx 4:00, 4:15, missing. Report actual assignments and tests.",
        it: "Avvia sul Mac un progetto Python usando solo risorse locali. Affida a un sottoagente locale frazioni.py per leggere minuti e secondi e sommare tre frazioni di staffetta. Affida a un altro classifica.py per ordinare i totali in secondi, con pari merito ed esclusione delle squadre incomplete. Chiedi a entrambi di testare i moduli indipendenti. Integra un tabellone con Volpe 4:20, 4:30, 4:10, Falco 4:15, 4:25, 4:20 e Lince 4:00, 4:15, assente. Mostra incarichi e test effettivi.",
      },
      check: {
        en: "Fox and Hawk tie for first at 13:00. Lynx stays unranked until its last time arrives.",
        it: "Volpe e Falco sono primi a pari merito in 13:00. Lince resta fuori classifica finché manca l’ultimo tempo.",
      },
    },
  ],
  cloud: [
    {
      id: "glider",
      summary: {
        en: "Steer a 3D glider between beacons on floating islands.",
        it: "Pilota un aliante 3D tra i fari delle isole sospese.",
      },
      blender: true,
      title: {
        en: "Flight over the archipelago",
        it: "Volo sull’arcipelago",
      },
      prompt: {
        en: "Delegate an original 3D browser game to Codex with Astra. Ask Astra to use the Blender connector to model a tiny glider, floating islands and beacons. Export the geometry into the project as text. Let me steer between the beacons with the arrow keys, score each beacon once, pause and restart. Use at most eight text files. Ask Claude Code to review collisions, scoring and restart. If Claude finds a problem, ask Astra to fix it and Claude to check again. Show the proposal and any remaining issues in chat.",
        it: "Delega a Codex con Astra un gioco 3D originale per browser. Chiedi ad Astra di usare il connettore Blender per modellare un piccolo aliante, isole sospese e fari. Esporta la geometria nel progetto come testo. Lasciami pilotare l’aliante tra i fari con le frecce, ottenere un solo punto per faro, mettere in pausa e ricominciare. Usa al massimo otto file di testo. Chiedi a Claude Code di controllare collisioni, punteggio e riavvio. Se trova un problema, chiedi ad Astra di correggerlo e a Claude di ricontrollare. Mostrami in chat la proposta e gli eventuali problemi rimasti.",
      },
      check: {
        en: "Check the Blender calls and the review in chat. After applying, cross one beacon twice to check scoring.",
        it: "Controlla in chat le chiamate a Blender e la revisione. Dopo aver applicato i file, attraversa due volte lo stesso faro per verificare il punteggio.",
      },
    },
    {
      id: "spotlights",
      summary: {
        en: "Save eight lights as a scene and fade between looks.",
        it: "Salva le scene e passa da una all’altra in dissolvenza.",
      },
      title: {
        en: "The stage lighting console",
        it: "La regia delle luci",
      },
      prompt: {
        en: "Delegate a browser-based stage lighting console to Codex with Astra. Use eight virtual spotlights, a stage preview, saved scenes and timed fades. The blackout button must override a fade instantly. Keep it self-contained in at most eight text files. Ask Claude Code to review blackout, scene recall and timing. Have Codex address any findings and Claude check the revision. Return the proposed files and the review in chat.",
        it: "Delega a Codex con Astra una console luci per browser. Prevedi otto fari virtuali, un’anteprima del palco, scene salvabili e dissolvenze a tempo. Il tasto di buio deve interrompere subito una dissolvenza. Mantieni il progetto autonomo in un massimo di otto file di testo. Chiedi a Claude Code di rivedere il buio, il richiamo delle scene e i tempi. Fai correggere gli eventuali problemi a Codex e ricontrollare la revisione a Claude. Riportami in chat i file proposti e il parere.",
      },
      check: {
        en: "Try blackout halfway through a fade. All eight lights should stay off.",
        it: "Premi buio a metà di una dissolvenza. Gli otto fari devono rimanere spenti.",
      },
    },
    {
      id: "orrery",
      summary: {
        en: "Turn a crank to move three planets in a 3D model.",
        it: "Gira una manovella per muovere tre pianeti in 3D.",
      },
      blender: true,
      title: {
        en: "Clockwork planets",
        it: "Pianeti a orologeria",
      },
      prompt: {
        en: "Delegate a browser orrery to Codex with Astra. Use the Blender connector to model a brass base, a crank and three planets on separate arms. Export the geometry as text. For each clockwise crank turn, advance the planets by 180°, 90° and 45°. Support dragging, keyboard controls and reset. Keep everything in at most eight text files. Ask Claude Code to review motion and reset, then have Astra fix any findings and Claude recheck. Show me the proposal and review in chat.",
        it: "Delega a Codex con Astra un planetario meccanico per browser. Usa il connettore Blender per modellare una base in ottone, una manovella e tre pianeti su bracci separati. Esporta la geometria come testo. A ogni giro orario della manovella fai avanzare i pianeti di 180°, 90° e 45°. Aggiungi trascinamento, comandi da tastiera e ripristino. Usa al massimo otto file di testo. Chiedi a Claude Code di rivedere il moto e il ripristino, ad Astra di correggere eventuali difetti e a Claude di ricontrollare. Mostra proposta e revisione in chat.",
      },
      check: {
        en: "Look for the Blender calls in chat. After eight full turns, all three arms should be back at their starting angles.",
        it: "Cerca le chiamate a Blender nella chat. Dopo otto giri completi i tre bracci devono tornare agli angoli iniziali.",
      },
    },
    {
      id: "filmstrip",
      summary: {
        en: "Cut and reorder animated scenes on a visual timeline.",
        it: "Taglia e riordina scene animate su una linea del tempo.",
      },
      title: {
        en: "A tiny film studio",
        it: "Un piccolo studio di montaggio",
      },
      prompt: {
        en: "Delegate a browser animation editor to Codex with Astra. Create three original vector scenes of a balloon taking off, drifting and landing, lasting 4, 6 and 5 seconds. Let me reorder, trim, scrub and undo edits. Show elapsed time and total duration. Use only inline artwork and at most eight text files. Ask Claude Code to review time boundaries and undo, have Astra correct any issues and Claude check again. Return the proposal and review in chat.",
        it: "Delega a Codex con Astra un editor di animazioni per browser. Crea tre scene vettoriali originali da 4, 6 e 5 secondi con una mongolfiera che decolla, vola e atterra. Fammi riordinare e tagliare le scene, scorrere i fotogrammi e annullare le modifiche. Mostra tempo trascorso e durata totale. Includi tutta la grafica in un massimo di otto file di testo. Chiedi a Claude Code di controllare passaggi e annullamento, ad Astra di correggere i difetti e a Claude di ricontrollare. Mostra proposta e revisione in chat.",
      },
      check: {
        en: "The film lasts 15 seconds. Shorten the middle scene by 2 seconds, then undo. The duration should go from 13 back to 15.",
        it: "Il film dura 15 secondi. Accorcia la scena centrale di 2 secondi, poi annulla. La durata deve passare da 13 a 15.",
      },
    },
    {
      id: "lanterns",
      summary: {
        en: "Explore a moonlit maze and light the way out.",
        it: "Esplora un labirinto al chiaro di luna e illumina l’uscita.",
      },
      title: {
        en: "Garden of lanterns",
        it: "Il giardino delle lanterne",
      },
      prompt: {
        en: "Delegate an original browser puzzle game to Codex with Astra. Draw a moonlit garden maze with three lanterns. Each lights once when reached. Unlock the gate only when all three are lit. Include arrow keys, touch controls, a move counter, reset and a hint for the next reachable lantern. Use at most eight self-contained text files. Have Claude Code review solvability, scoring and reset. Ask Astra to fix any defects and Claude to recheck. Show me the proposed files and review in chat.",
        it: "Delega a Codex con Astra un rompicapo originale per browser. Disegna un labirinto in un giardino al chiaro di luna con tre lanterne. Ognuna si accende una volta quando la raggiungo. Apri il cancello solo dopo la terza. Aggiungi frecce, comandi touch, contatore delle mosse, riavvio e un indizio per la prossima lanterna raggiungibile. Usa al massimo otto file di testo autonomi. Fai controllare a Claude Code percorsi, punteggio e riavvio. Chiedi ad Astra di correggere i difetti e a Claude di ricontrollare. Mostra proposta e revisione in chat.",
      },
      check: {
        en: "Visit one lantern twice. The gate must stay closed until you have lit all three distinct lanterns.",
        it: "Passa due volte sulla stessa lanterna. Il cancello deve restare chiuso finché non hai acceso tutte e tre le lanterne.",
      },
    },
    {
      id: "windfarm",
      summary: {
        en: "Compare output as the wind changes across a valley.",
        it: "Confronta la produzione al variare del vento nella valle.",
      },
      title: {
        en: "Wind across the valley",
        it: "Il vento nella valle",
      },
      prompt: {
        en: "Delegate a browser simulation of a wind farm to Codex with Astra. Draw six turbines with individual on and off controls, a shared wind speed slider and a production chart. For this fictional model each active turbine generates 2 kW at 5 m/s, scales with the cube of speed and caps at 16 kW. Allow speeds from 0 to 15 m/s. Include a one-hour energy estimate. Use at most eight text files. Ask Claude Code to review units and limits, Astra to fix any issues and Claude to recheck. Show proposal and review in chat.",
        it: "Delega a Codex con Astra un simulatore eolico per browser. Disegna sei turbine con interruttori separati, un cursore per il vento e un grafico della produzione. Nel modello immaginario ogni turbina attiva produce 2 kW a 5 m/s. La potenza cresce con il cubo della velocità fino al massimo di 16 kW per turbina. Permetti velocità da 0 a 15 m/s. Stima l’energia in un’ora. Usa al massimo otto file di testo. Chiedi a Claude Code di rivedere unità e limiti, ad Astra di correggere i difetti e a Claude di ricontrollare. Mostra proposta e revisione in chat.",
      },
      check: {
        en: "With five turbines on, 5 m/s gives 10 kW. At 10 m/s the total reaches 80 kW and stays there at 15 m/s.",
        it: "Con cinque turbine accese, a 5 m/s ottieni 10 kW. A 10 m/s arrivi a 80 kW e a 15 m/s il totale resta invariato.",
      },
    },
  ],
};
