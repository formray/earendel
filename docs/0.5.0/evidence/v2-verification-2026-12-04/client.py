import json, sys, urllib.request
HOST, TOKEN = sys.argv[1], open(sys.argv[2]).read().strip()
req = urllib.request.Request(HOST + "/earendel/verification", headers={"Authorization": f"Bearer {TOKEN}"})
try:
    with urllib.request.urlopen(req, timeout=30) as r: print(r.status, r.read().decode()[:300])
except urllib.error.HTTPError as e: print(e.code, e.read().decode()[:300])
