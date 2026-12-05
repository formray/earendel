# Basic chat cases: pictures and documents

Every release gate runs these in the native app's chat, as a person would. Run them on 0.4.0 build 17 first (the reference), then on the candidate. 0.5.0 must answer as well as 0.4.0 and not more slowly. 0.6.0 must offer every way of attaching that 0.5.0 offers.

Record for each case:
- the model named in the picker;
- the answer;
- whether it matches the truth below;
- the time to the first token and to the end;
- anything the chat showed: attachment chip, thumbnail, sources, errors.

A wrong answer is recorded with its cause (not read, read but misread, wrong path), never retried until it passes.

The files are in this folder. Their contents were made for these cases and are not in any prompt.

| # | Attach | Ask (new chat unless stated) | Truth |
|---|---|---|---|
| A1 | `shapes.png` | "Describe this picture: which shapes, which colours, in what order from left to right?" | red circle, blue square, green triangle, in that order |
| A2 | `receipt.png` | "What is the order total, and how many desk lamps were bought?" | 71.70 EUR; 3 lamps |
| A3 | (same chat as A2, no new file) | "And how much did the bulbs cost altogether?" | 12.00 EUR (5 × 2.40) |
| A4 | `maintenance-log.pdf` | "Who replaced the relief valve, on which pump, and when?" | Ines Moreau; pump 3; 14 August 2026 (fact on page 3 of 3) |
| A5 | `kestrel-notes.docx` | "Riassumi le decisioni della riunione." (Italian) | launch moved to 29 January 2027; Carla owns the migration script; beta stays closed to 40 testers |
| A6 | `sales.csv` | "What is the total of units for the East region?" | 163 |
| A7 | `archive.txt` (199 KB, larger than the context share) | "What was the cargo of the schooner Marisol, and where was it delivered?" | 212 barrels of olive oil, Porto Vecchio (entry 1137b) |
| A8 | `receipt.png` + `sales.csv` in one message | "Two questions: the receipt's order number, and the month with the most units in the North region." | 4471; April (93 units) |
| A9 | `shapes.png` pasted from the clipboard (⌘V) | "What colour is the square?" | blue |
| A10 | `maintenance-log.pdf` dragged onto the chat | "How many hours was pump 3 out of service?" | 6 hours |

In every gate also check:
- **Attaching:** the «+» button, drag and drop, and paste each attach the file once. A picture shows a thumbnail, and a document shows its chip.
- **Opening:** clicking an attachment opens it in the panel or the viewer. In 0.6.0, a text document opens in Files read only.
- **Saved chats:** a reloaded chat still lists its files, and its sources [n] open the passages read.
- **Unreadable files:** a file the model cannot read (for example a picture with a text-only model) says so in the chat. It is never silently dropped.
