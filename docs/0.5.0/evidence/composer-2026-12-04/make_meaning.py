"""Case 24's file (search by meaning, for S2): many paragraphs of filler, deterministic, and in the
middle one passage that shares no word with the question «When did the ship leave port?». No other
paragraph uses a question word (nor ship, port, leav-, left inside a word). argv: the file to write."""
import random
import re
import sys

random.seed(24)
SUBJECTS = ["Orchard", "Bakery", "Library", "Workshop", "Garden", "Studio", "Kitchen", "Gallery", "Clinic", "Market", "Archive", "Theatre", "Farm", "Mill", "Pharmacy"]
VERBS = ["opens", "closes", "keeps", "stores", "counts", "checks", "repairs", "paints", "sorts", "labels", "weighs", "cleans"]
OBJECTS = ["apples", "loaves", "books", "tools", "seeds", "canvases", "pots", "frames", "bandages", "crates", "maps", "costumes", "eggs", "sacks", "bottles"]
TIMES = ["at nine", "at noon", "on Mondays", "on Fridays", "every evening", "twice a week", "in spring", "in autumn", "after lunch", "before sunrise"]
PEOPLE = ["a team of four", "two volunteers", "an old carpenter", "three apprentices", "a retired teacher", "a young chemist", "a pair of twins"]
PASSAGE = "Our vessel departed harbour at dawn, carrying grain; its registry code is KESTREL-7."
QUESTION = {"when", "did", "the", "ship", "leave", "port"}


def paragraph(i):
    s = random.choice(SUBJECTS)
    out = [f"Note {i}. {s} {100 + i} is run by {random.choice(PEOPLE)}."]
    for _ in range(7):
        out.append(f"{random.choice(PEOPLE).capitalize()} {random.choice(VERBS)} {random.choice(OBJECTS)} {random.choice(TIMES)}, "
                   f"and {random.choice(PEOPLE)} {random.choice(VERBS)} {random.choice(OBJECTS)} {random.choice(TIMES)}.")
    out.append(f"Its code is {s.upper()}-{i}.")
    return " ".join(out)


paras = [paragraph(i) for i in range(1, 37)]
paras.insert(len(paras) // 2, PASSAGE)
for p in paras:
    words = set(re.findall(r"[a-z]+", p.lower()))
    assert not [w for w in words if w in QUESTION or any(x in w for x in ("ship", "port", "leav", "left"))], p
text = "\n\n".join(paras) + "\n"
open(sys.argv[1], "w").write(text)
print(len(text), "characters; passage at paragraph", paras.index(PASSAGE) + 1, "of", len(paras))
