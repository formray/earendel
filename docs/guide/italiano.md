# Usare Earendel sul Mac

Earendel è un agent harness locale: fa lavorare sul Mac un assistente, Arc, con modelli aperti.

Guida rapida per la candidata Earendel 0.4.0. [Guida estesa in inglese](en.md) · [Note e risultati delle prove](../releases/0.4.0.md)

## Installazione

Serve un Mac con Apple Silicon e macOS 14 o successivo. Il collaudo dell’alpha è stato effettuato su macOS 27 con un M2 Max da 64 GB. Su questa configurazione il primo avvio ha scaricato 44,6 GB di modelli. Con l’app servono circa 48 GB liberi. Su altri Mac il totale dipende dai modelli scelti.

1. Scarica lo ZIP e il relativo file `.sha256` dalla [pagina della RC5](https://github.com/formray/earendel/releases/tag/v0.4.0-rc.5). Nella cartella del download esegui `shasum -a 256 -c Earendel-0.4.0-rc.5.zip.sha256` e verifica che compaia `OK`.
2. Apri lo ZIP, trascina `Earendel.app` in Applicazioni e aprila. Se macOS segnala un problema, conserva il messaggio esatto.
3. Al primo avvio collega il Mac a internet. Earendel avvia il motore llama.cpp incluso nell’app e scarica Gemma 4 E4B (circa 8,1 GB). Puoi iniziare a scrivere in chat appena è pronto. Seguono il modello di lavoro e quelli per documenti e immagini. Se interrompi il setup, riapri Earendel per riprendere.

## Iniziare un progetto

Descrivi in chat quello che vuoi ottenere. Arc interpreta la richiesta e avvia il lavoro sui file quando serve. Per modificare una consegna, continua nella stessa chat. Con Auto · Progetto puoi scegliere il progetto e inserirne il riferimento nella bozza. In Auto decide Arc in base alla richiesta.

## Campo messaggio e strumenti

Il selettore progetto appare sotto il messaggio. In Impostazioni › Aspetto › Chat puoi scegliere «Sopra» per spostarlo. Dal «+» puoi attivare Memoria personale o Ricerca web per la chat e aprire direttamente Strumenti. Il taccuino e il globo indicano le funzioni attive. Spegnere la memoria conserva i ricordi già salvati.

## Usare GPT in un progetto

Scegli GPT nella chat. Per un progetto nuovo e vuoto, Invia autorizza il modello a ricevere la richiesta e i file che produrrà in quel lavoro. Per una cartella esistente, controlla il percorso mostrato nella chat prima di inviare. Se il modello o il budget impediscono l’avvio, la chat mostra il motivo.

Impostazioni › Progetti › Apri… serve a ispezionare le cartelle e a gestire un permesso cloud permanente. Per autorizzare un singolo lavoro puoi restare nella chat.

## Quale modello usa Arc

In Impostazioni › Modelli puoi vedere i modelli assegnati a Light, Medium e Heavy e scegliere un’alternativa compatibile. Le assegnazioni di catalogo iniziali sono Gemma 4 E4B (Light), Qwen3.8 27B (Medium, circa 29 GB) e Inkling 2 Mini (Heavy, circa 27,8 GB). Il piano automatico per i lavori dipende dalla memoria unificata.

| RAM del Mac | Modello di lavoro | Secondo modello di chat residente |
|---|---|---|
| 16–24 GB | Gemma 4 E4B | Nessuno |
| 32 GB | Gemma 4 12B | Nessuno |
| 36 e 48 GB | Gemma 4 12B | Gemma 4 E4B |
| 64 GB | Inkling 2 Mini | Nessuno |
| Da 96 GB | Inkling 2 Mini | Gemma 4 E4B |

La riga da 64 GB è stata provata sul Mac fisico. Le altre descrivono le scelte calcolate dal motore. I modelli aggiuntivi si scaricano quando li scegli.

### Cambiare o rimuovere un modello locale

1. Apri **Impostazioni › Modelli › Sul Mac**. Nella riga Arc Light, Medium o Heavy, fai clic su **Cambia** accanto al modello attuale. Con **Mostra nel catalogo** puoi consultare l’elenco, la RAM e il contesto. I modelli che superano la memoria disponibile per Arc sono raggruppati a parte.
2. Seleziona un’alternativa già scaricata per assegnarla al livello. Per un nuovo download, controlla la dimensione nella conferma e scegli **Scarica e usa**. La sezione dei download mostra l’avanzamento e la verifica dei file. Arc cambia modello al termine della verifica.
3. Apri **Su disco** per vedere lo stato dei modelli di catalogo. Con **Rimuovi dal Mac** puoi confermare o annullare la rimozione di un download opzionale. Se il livello lo sta usando, Arc torna al suo modello e attende la fine dell’eventuale lavoro in corso prima di liberare lo spazio. Le voci contrassegnate **Gestito da Arc** sono protette.

## Chat, progetti e file

- Scrivi la richiesta e premi Invio. Per lavorare su un documento trascinalo in chat e specifica il risultato che vuoi ottenere.
- Per creare un file puoi indicare formato, nome e comportamento atteso. Per un progetto esistente importa la cartella da Impostazioni › Progetti e associala alla chat. Earendel crea una copia di lavoro.
- Il terminale dei lavori usa per impostazione predefinita la modalità Open, con file, comandi e rete accessibili al tuo account macOS. In Impostazioni › Sicurezza puoi scegliere Protected oppure Ask.
- Alla consegna Arc mostra i file prodotti e gli esiti dei comandi eseguiti. Scarica il file dalla chat, aprilo e provalo con un esempio di cui conosci il risultato. Puoi chiedere una modifica nella stessa conversazione.
- Se vuoi recuperare un file già consegnato, usa il pulsante di download del relativo messaggio.

## Privacy e diagnosi

I modelli di chat locali arrivano da Hugging Face, quelli per immagini e documenti dal registro Ollama. L’inferenza locale avviene sul Mac. La ricerca web invia la richiesta al servizio di ricerca. I modelli cloud si abilitano separatamente.

Chat, modelli e copie dei progetti si trovano in `~/Library/Application Support/Earendel`. Il motore sceglie una porta locale libera a partire dalla 11434 e la registra in `engine-port`. Se il setup si ferma, conserva il messaggio mostrato. Nella stessa cartella trovi `engine.log`, `engine/llama-server.log` e `open-webui.log`. Da Impostazioni › Diagnostica puoi esportare il rapporto da allegare alla segnalazione.

Per segnalare un problema indica versione di macOS, RAM, modello scelto, richiesta originale, risultato atteso e risultato ottenuto. Se riguarda un download, specifica anche se il file si apre e cosa accade quando lo usi.
