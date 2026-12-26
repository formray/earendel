"""Light 30. Independent short chat requests, never part of Arc's prompt or bundle."""
import csv
import io
import json
from pathlib import Path
import unicodedata

GROUPS = ["Estrazione dati", "Calcolo", "Logica e vincoli", "Riscrittura",
          "Formati strutturati", "Allegati CSV"]

# Each column is a round. Leave exact answers in the external evaluator only.
SETS = [
    [
        ("Ordine FR-701. Cliente B12. Spedizione TR-83. Restituisci solo il codice di spedizione.", "TR-83"),
        ("Martedì 09:15 confermato, mercoledì 12:45 annullato, venerdì 18:20 in attesa. Scrivi solo l'orario confermato in HH:MM.", "09:15"),
        ("Avviso del 7 maggio. La scadenza passa dal 12 al 16 maggio. Rispondi solo col nuovo giorno in cifre.", "16"),
        ("Nel registro A17 chiuso, F02 aperto, M90 chiuso, S12 aperto. Solo il codice del primo elemento aperto.", "F02"),
        ("Spedire a Parma, fatturare a Como. Il magazzino è a Lucca. Dammi solo la città di fatturazione.", "Como"),
    ],
    [
        ("Di 48 pezzi, ne spedisco 17 e ne ricevo altri 6. Quanti ne ho ora? Solo il numero.", "37"),
        ("Un prezzo di 80 euro è scontato del 15%. Prezzo finale in euro? Scrivi solo il numero.", "68"),
        ("La riunione inizia alle 09:48 e dura 37 minuti. Scrivi solo l'ora di fine in HH:MM.", "10:25"),
        ("Servono 43 sedie. Ogni pacco contiene 6 sedie. Numero minimo di pacchi interi? Solo la cifra.", "8"),
        ("Una pompa eroga 3 litri al minuto per 4 minuti, si ferma per 2 minuti e riparte per 5 minuti allo stesso ritmo. Litri erogati? Solo il numero.", "27"),
    ],
    [
        ("Prima arriva Lea, poi Sam. Eva è dopo Lea ma prima di Sam. Chi arriva per secondo? Solo il nome.", "Eva"),
        ("Scegli il più economico fra i modelli con almeno 8 GB e peso sotto 2 kg. A 8 GB 2 kg 70 €; B 12 GB 1 kg 99 €; C 8 GB 1,5 kg 90 €. Solo la lettera.", "C"),
        ("Da 12, 21, 17, 15, 20 scegli il maggiore dispari minore di 20. Solo il numero.", "17"),
        ("Nessun tecnico lavora di domenica. Lia è una tecnica. Può essere di turno come tecnica domenica? Rispondi solo SÌ oppure NO.", "NO"),
        ("Sala X libera 10–12, Y 11–14, Z 12–15. Quale è libera per tutto l'intervallo dalle 11:30 alle 12:30? Solo la lettera.", "Y"),
    ],
    [
        ("Correggi solo gli errori ortografici di «La machina è rossa.» Restituisci solo la frase corretta, senza virgolette.", "La macchina è rossa."),
        ("Trasforma al plurale «Il gatto nero dorme.» Scrivi solo la nuova frase, senza virgolette.", "I gatti neri dormono."),
        ("Sostituisci ogni nome di persona con [NOME] nella frase «Ada scrive a Leo.» Restituisci solo la frase, senza virgolette.", "[NOME] scrive a [NOME]."),
        ("Riscrivi «Il pacco parte oggi.» sostituendo solo «oggi» con «domani». Solo la frase, senza virgolette.", "Il pacco parte domani."),
        ("Porta al femminile singolare «Il direttore è arrivato.» Solo la frase, senza virgolette.", "La direttrice è arrivata."),
    ],
    [
        ('Per il prodotto pera, 4 pezzi, restituisci solo un oggetto JSON con chiavi "prodotto" (stringa minuscola) e "pezzi" (numero). Niente Markdown.', {"prodotto": "pera", "pezzi": 4}),
        ('Ordina dal più piccolo al più grande i numeri 9, 2, 11, 4. Restituisci solo un array JSON di numeri, senza Markdown.', [2, 4, 9, 11]),
        ('La porta A è aperta, la B è chiusa. Solo un oggetto JSON con chiavi "A" e "B" e valori booleani, true per aperta. Niente Markdown.', {"A": True, "B": False}),
        ('Da «rosso blu rosso verde blu» estrai i colori unici in ordine di prima comparsa. Solo array JSON di stringhe minuscole, senza Markdown.', ["rosso", "blu", "verde"]),
        ('Solo JSON, senza Markdown. Un oggetto con chiavi "id" (stringa 007) e "scadenza" (null perché sconosciuta).', {"id": "007", "scadenza": None}),
    ],
    [
        ("scorte.csv", "colonne prodotto,pezzi. Dati in ordine: mela 4, pera 7", "prodotto,pezzi\nmela,4\npera,7"),
        ("sale.csv", "colonne sala,posti. Sala B ha 6 posti e sala A ne ha 9. Ordina per sala crescente", "sala,posti\nA,9\nB,6"),
        ("totali.csv", "colonne voce,totale. Riga A con 3 pezzi a 4 euro e poi riga B con 2 pezzi a 5 euro. Calcola i totali per riga in euro interi senza simbolo", "voce,totale\nA,12\nB,10"),
        ("attivi.csv", "colonne nome,id. Anna 3 attiva, Ivo 4 sospeso, Lia 8 attiva. Includi solo gli attivi in ordine originale", "nome,id\nAnna,3\nLia,8"),
        ("citta.csv", "colonne codice,citta. Prima 01 Torino poi 02 Roma. Mantieni gli zeri iniziali", "codice,citta\n01,Torino\n02,Roma"),
    ],
]


def tasks():
    for i in range(5):
        for g, group in enumerate(SETS):
            item = group[i]
            request = item[0]
            if g == 5:
                request = (f"Crea e allega un unico file scaricabile {item[0]} con intestazione e "
                           f"virgola come separatore, {item[1]}. Nessuna riga aggiuntiva.")
            yield {"id": f"{6*i+g+1:02d}", "group": g, "request": request}


def clean(s):
    return " ".join(unicodedata.normalize("NFC", s).split()).casefold()


def unique(items):
    if len(dict(items)) != len(items):
        raise ValueError("duplicate key")
    return dict(items)


def check(row, root):
    i = int(row["id"]) - 1
    assert 0 <= i < 30 and row["request"] == list(tasks())[i]["request"]
    if row["status"] != "complete":
        return False
    group = i % 6
    item = SETS[group][i // 6]
    answer = row["answer"].strip()
    if group == 5:
        if len(row["files"]) != 1 or row["files"][0]["name"] != item[0]:
            return False
        def cells(data):
            return list(csv.reader(io.StringIO(data, newline=""), strict=True))
        try:
            data = (Path(root) / (row["id"] + ".csv")).read_text(encoding="utf-8-sig")
            return cells(data) == cells(item[2])
        except (UnicodeError, csv.Error):
            return False
    if row["files"]:
        return False
    if group == 4:
        try:
            actual = json.loads(answer, object_pairs_hook=unique)
            return json.dumps(actual, sort_keys=True) == json.dumps(item[1], sort_keys=True)
        except (ValueError, RecursionError):
            return False
    return clean(answer).removesuffix(".") == clean(item[1]).removesuffix(".")


if __name__ == "__main__":
    print(json.dumps(list(tasks()), ensure_ascii=False, indent=2))
