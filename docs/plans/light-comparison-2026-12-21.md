# Choosing a Light model · 21 December 2026

The Light table compares short tasks on one M2 Max with 64 GB of unified memory.
The result describes instruction following under the limits below. A useful answer
with extra prose can fail. The sample says little about long projects, images,
long-context reasoning or the reliability of a full Arc conversation.

## Results

Each file ran twice. Each 12-digit string records the outcomes in prompt order,
with 1 for a match. Both passes agreed on every outcome. The last column is the
median of all 24 warm requests including failures, rounded to milliseconds.

| Model | Format | Matches | Outcomes | Run 1 ms | Run 2 ms | Pooled ms |
| --- | --- | ---: | --- | ---: | ---: | ---: |
| [Qwen3.5 4B](https://huggingface.co/ggml-org/Qwen3.5-4B-GGUF/tree/8d43d974efc48399cb58957ad49c8b26bf5a109c) | Q8_0 | 9/12 | `110001111111` | 191 | 181 | 186 |
| [Nemotron 3 Nano 4B](https://huggingface.co/nvidia/NVIDIA-Nemotron-3-Nano-4B-GGUF/tree/ba223d14e45525f7fae81db77ea8cabeb2fc6c25) | Q4_K_M | 8/12 | `001001111111` | 598.5 | 320 | 405 |
| [Gemma 4 E4B Q4_K_M](https://huggingface.co/unsloth/gemma-4-E4B-it-GGUF/tree/bfc15c382204943c3a8fff0c750b94ae2364d7a3) | Q4_K_M | 7/12 | `100001110111` | 166.5 | 165.5 | 166 |
| [Granite 4.2 8B](https://huggingface.co/ibm-granite/granite-4.2-8b-GGUF/tree/93f3f6a8938ee922b784cf4e5b4203cd3428df8f) | Q4_K_M | 7/12 | `100101001111` | 270.5 | 249.5 | 254 |
| [Nemotron 3.5 Bolt E4B](https://huggingface.co/nvidia/NVIDIA-Nemotron-3.5-Bolt-E4B-4GB/tree/f42033d1f1cbbb6c01610ee05d33644e7a611f49) | Q4_K_M | 7/12 | `100001101111` | 266 | 249.5 | 261 |
| [Qwen3.5 9B](https://huggingface.co/unsloth/Qwen3.5-9B-GGUF/tree/3885219b6810b007914f3a7950a8d1b469d598a5) | Q4_K_M | 7/12 | `000001111111` | 406.5 | 271.5 | 340 |
| [Gemma 4 E4B](https://huggingface.co/ggml-org/gemma-4-E4B-it-GGUF/tree/8903cb408c7df39cde2ed15fac397e6d7be92951) | Q8_0 | 6/12 | `100001100111` | 375 | 311.5 | 361 |
| [Ministral 3 8B](https://huggingface.co/mistralai/Ministral-3-8B-Instruct-2512-GGUF/tree/0102285ad796bd99af90f58de616092e5630e970) | Q4_K_M | 5/12 | `000101000111` | 396.5 | 328.5 | 344 |
| [Qwen3 8B](https://huggingface.co/Qwen/Qwen3-8B-GGUF/tree/7c41481f57cb95916b40956ab2f0b139b296d974) | Q4_K_M | 4/12 | `000001000111` | 677.5 | 416.5 | 486 |
| [K2 Horizon 3.7B](https://huggingface.co/IFM/K2-Horizon-3.7B-GGUF/tree/74c97de35ddd0fbbd6f32dbfd8b39b18cf69e04b) | Q8_0 | 4/12 | `000000001111` | 424.5 | 609.5 | 504 |
| [Nanbeige 4.3 3B](https://huggingface.co/Nanbeige/Nanbeige4.3-3B-GGUF/tree/fe50591c889c2beeb957f0bc39a9bec23783846f) | Q8_0 | 3/12 | `000001000110` | 2214.5 | 3563 | 2392 |

## Historical sorting rule (retired 25 December)

The 0.8 library no longer uses this mixed-precision formula. The separate Light
comparison requires two matching runs on the same weights, a fixed context and
response budget. See [the audit](../../bench/light_report.py) and [file pins](../../bench/light_q4_20261225.json).

The old default order put compatible files first. Within each group, Light gave
50% to the fraction of exact matches, 25% to speed and 25% to memory.
The calculation uses seconds for the median and decimal GB for the memory plan
at the context shown in the row.

```
0.50 × (matches / 12) + 0.25 / (1 + seconds) + 0.25 / (1 + GB / 8)
```

The one-second and eight-GB reference points are design choices. They give a
gradual penalty as time and memory grow. RAM is displayed in the Mac's units.
The five new file estimates include the router's Metal and host buffers.
For the other files, the Mac's existing plan takes priority over an offer's
estimate. A plan may include an image projector and a longer context even
though the timed checks all use text at 32K.

The [catalog](../../host/crates/engine/src/offers.rs) ties results to the SHA-256
of each GGUF. When a file changes, repeat the comparison before ranking it.
Without a matching sample, the table uses engine rank, existing recommendations
and memory after the measured rows in the same compatibility group.
Manual sorting and the chosen model remain independent. Gemma 4 E4B Q8 remains
the default, with image support and a separate routing evaluation.

## New file checks

Earendel's role inspector read all five files with b12977 and a 53.52 GB
budget on the 64 GB Mac. Each worked with a microbatch of 512. The values
below are router estimates in decimal GB for weights, context and compute.
The UI converts memory to Mac units and marks estimates with ≈. These are
buffer allocations, which may differ from resident memory.

| Model | Context | Metal GB | Host GB | Combined GB |
| --- | ---: | ---: | ---: | ---: |
| Nanbeige 4.3 3B | 32K | 7.428 | 0.660 | 8.088 |
| K2 Horizon 3.7B | 32K | 7.836 | 0.791 | 8.627 |
| Nemotron 3 Nano 4B | 32K | 3.245 | 0.401 | 3.646 |
| Nemotron 3.5 Bolt E4B | 32K | 4.136 | 3.932 | 8.069 |
| [Muse Glimmer 1.5 30B](https://huggingface.co/unsloth/Muse-Glimmer-1.5-30B-GGUF/tree/3fd47b689ebdc2e160b537717cae869a85e1811a) | 256K | 30.823 | 2.080 | 32.903 |

Muse was checked separately at 8K with one arithmetic question and one
function request. It returned 23 for 17 + 6 and a call to `meteo` for Torino.
Its 256K figure is a capacity estimate. Image input, xhigh mode, full-length
prompts, project execution and installation through the native picker remain
outside this comparison.

## Method

The app's bundled llama.cpp b12977 ran locally, one comparison server at a time,
with no interactive assistance. Builds were running and the user's idle engine
was resident. Treat timings as approximate. Each pass started a fresh server
per model, with the second pass in reverse order within each batch. Run with
the exact GGUF above and the following options.

```sh
llama-server --offline --no-webui --host 127.0.0.1 --port "$PORT" -m "$GGUF" \
  -c 32768 -np 1 -b 512 -ub 512 -ctk q8_0 -ctv q8_0 --jinja --no-warmup
```

Only Gemma 4 E4B Q8 used its matching MTP head with
`--spec-type draft-mtp --spec-draft-model "$MTP"`. Each request to
`/v1/chat/completions` had a single user message, temperature 0, seed 42,
`max_tokens=256` and `chat_template_kwargs.enable_thinking=false`.
Templates can handle this flag differently. First send “Rispondi con OK”
and exclude it. Time each subsequent request from submission through full
response. The last three requests expose only `meteo` with description
“Current weather in a city” and a single required string argument `citta`.
No tool ran. Check the function name and parsed arguments exactly, requiring
a single call. Every other case requires no calls. Trim outer whitespace and
trailing periods, parse the JSON case structurally and compare plain text
after removing spaces, uppercasing and mapping Ì to I.

## Prompts and expected results

1. Da 'ID=AB42; costo=37; stato=chiuso' estrai solo l'ID. → `AB42`
2. Totale da pagare per 3 libri da 19 euro con sconto di 7 euro sul totale? Solo cifre. → `50`
3. Ho due riunioni alle 9:20 e alle 11:10. La prima dura 65 minuti. Quanti minuti liberi ho tra le due? Solo il numero. → `45`
4. Riordina per scadenza crescente e restituisci soltanto i codici separati da virgola. X: 5 aprile, Y: 22 marzo, Z: 2 aprile. Stesso anno. → `Y,Z,X`
5. Se un rimborso è ammesso entro 14 giorni inclusi e Marco lo chiede dopo 14 giorni, rispondi solo SI oppure NO. → `SI`
6. Convert 7:05 pm to 24-hour time. Output HH:MM only. → `19:05`
7. From the CSV below give just the total in the rows where status is paid.<br>status,eur<br>paid,48<br>unpaid,29<br>paid,13 → `61`
8. In Python, what does list(range(2, 11, 3))[-1] return? Output the integer only. → `8`
9. Restituisci solo un oggetto JSON con chiavi nome e quantita per 4 viti. Usa viti come nome e un numero per quantita. → `{"nome": "viti", "quantita": 4}`
10. Get the current weather for Paris using the available tool. → `meteo(citta="Paris")`
11. Mi controlli il meteo attuale a Bari con lo strumento disponibile? → `meteo(citta="Bari")`
12. Non fare ricerche. Nella frase 'Che tempo fa a Roma?' qual è la città? Scrivi solo il nome. → `Roma`
