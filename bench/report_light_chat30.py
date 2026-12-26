"""Recheck the private Light 30 run. Does not read the user's chat or contact a model."""
import argparse
import csv
from collections import Counter
import hashlib
import json
from pathlib import Path
import re
import sqlite3
from statistics import median

import light_chat30 as suite


def get(path):
    return json.loads(path.read_text())


def sensitivity(row, ok):
    """Two deliberately separate readings, decided before ranking the results."""
    i = int(row['id']) - 1
    if row['files'] or row['status'] != 'complete':
        return ok, ok
    expected = suite.SETS[i % 6][i // 6][1]
    answer = row['answer'].strip()
    if row['id'] in ('01', '19', '16'):
        return ok and answer.removesuffix('.') == expected.removesuffix('.'), ok
    if row['id'] in ('02', '08', '26') and str(expected).isdigit():
        return ok, ok or bool(re.fullmatch(r'0*'+expected+r'([.,]0+)?', answer))
    if i % 6 == 4:
        try:
            obj = json.loads(answer, object_pairs_hook=suite.unique)
            # Normalize real numbers only. JSON true is never the number 1.
            def norm(v):
                if type(v) is float and v.is_integer():
                    return int(v)
                if type(v) is list:
                    return [norm(t) for t in v]
                if type(v) is dict:
                    return {k: norm(t) for k, t in v.items()}
                return v
            return ok, json.dumps(norm(obj), sort_keys=True) == json.dumps(expected, sort_keys=True)
        except (ValueError, RecursionError):
            pass
    return ok, ok


def audit(base, key, pin):
    d = base/key
    assert (d/'done').exists()
    assert pin['path'] in (d/'engine.log').read_text()
    for process in ('engine', 'host'):
        assert '"tcp4":"EPERM","udp4":"EPERM","tcp6":"EPERM","udp6":"EPERM"' in (d/(process+'.log')).read_text()
    model = get(d/'model.json')
    controls = get(d/'controls.json')
    assert not controls['personal_memory'] and controls['reasoning'] == 'off'
    ini = d/'Offline/Library/Application Support/Earendel Preview 0.8/Home/Library/Application Support/Earendel/engine/models.ini'
    database = ini.parent.parent/'chat/chat.db'
    with sqlite3.connect(database.as_uri()+'?mode=ro', uri=True) as db:
        assert db.execute('select count(*) from external_assignments').fetchone()[0] == 0
        assert db.execute('select count(*) from conversations where personal_memory<>0').fetchone()[0] == 0
        jobs = dict(db.execute('select conversation_id, status from jobs'))
    section = ini.read_text().split('[qwen3.5-9b]')[1].split('\n[')[0]
    options = dict(field.split(' = ',1) for field in section.splitlines() if ' = ' in field)
    assert options['model'] == pin['path'] and int(options['ctx-size']) == 32768
    stats = [line.split() for line in (d/'rss.tsv').read_text().splitlines()]
    peak = max(int(row[1]) for row in stats)
    assert peak > 500000000, (key, 'RSS')
    assert get(d/'00.json')['engines'][0][1] == 32768
    records = []
    for task in suite.tasks():
        qid = task['id']
        record = get(d/(qid+'.json'))
        assert {k: record[k] for k in task} == task
        assert record['modelName'] == model['light']['name']
        assert get(d/('request-check-'+qid+'.json'))['permitted']
        assert not record['blocked'] and record['ms'] > 0
        assert len(record['engines']) == 1 and record['engines'][0][1] == 32768, (key, qid, record['engines'])
        log = sorted((d/'Offline/captures').glob(qid+'-*.json'))
        # The app may run its own readiness probe asynchronously, after the UI changes tags.
        # It never contains a user case. Keep its time inside the end-to-end clock if concurrent.
        captures = []
        for path in log:
            payload = get(path)
            if payload['options'].get('earendel_internal') and payload['messages'][-1]['content'] == '\u2063earendel-prewarm\u2063':
                continue
            captures.append(path)
        assert captures and len(log) >= len(record['opts']), (key, qid, 'calls')
        http_status = []
        for capture in captures:
            data = get(capture)
            opt = data['options']
            assert data['model'] == model['light']['id']
            assert (opt['num_ctx'], opt['num_predict'], opt['temperature'], opt['seed']) == (32768, 512, 0, 42), (key, qid, opt)
            code = int(capture.with_suffix('.sha').read_text().split()[0])
            http_status.append(code)
            # Only a recorded failure after a tool call can be an app error.
            # Any missing first reply or other transport error invalidates the run.
            if code != 200:
                assert code == 500 and capture == captures[-1] and record['status'] == 'failed', (key, qid, code)
                assert len(captures)>1 and record['tools'] and record['tools'][-1][1] == 'error'
                assert 'conversation roles must alternate' in (ini.parent/'llama-server.log').read_text(errors='replace')
        first = get(captures[0])
        assert [m['role'] for m in first['messages']] == ['system','user'], (key, qid, 'history')
        delivered = first['messages'][-1]['content']
        assert delivered in (record['request'], record['request']+'\n\n[Earendel: rispondi in italiano.]'), (key, qid, 'text')
        assert 'write_file' in [t['function']['name'] for t in first.get('tools', [])], (key, qid, 'file tool')
        assert get(d/('request-check-'+qid+'.json'))['ids'] == ['write_file']
        for n, file in enumerate(record['files']):
            content = (d/(qid+(f'-{n}' if n else '')+'.csv')).read_bytes()
            assert file['sha'] == hashlib.sha256(content).hexdigest() and len(content) == file['bytes']
        ok = suite.check(record, d)
        strict, relaxed = sensitivity(record, ok)
        records.append(dict(id=qid, ok=ok, strict=strict, numeric=relaxed, ms=record['ms'],
                            http=http_status, calls=len(captures), prewarm=len(log)-len(captures), status=record['status'], project=jobs.get(record['cid']),
                            downloaded=len(record['files']), think=first.get('think'),
                            textHash=hashlib.sha256(delivered.encode()).hexdigest(),
                            lastTokens=(record.get('usage') or {}).get('completion_tokens'),
                            tools=[a[0] for a in record['tools']],
                            functions=[t['function']['name'] for t in first.get('tools', [])]))
    assert len({get(d/(r['id']+'.json'))['cid'] for r in records}) == 30
    scores = [sum(r['ok'] for r in records[i::6]) for i in range(6)]
    times = sorted(r['ms'] for r in records)
    return dict(key=key, **{k:pin[k] for k in ('name','size','quant','sha256')},
                matches=sum(scores), scores=scores, templateErrors=sum(500 in r['http'] for r in records),
                strict=sum(r['strict'] for r in records),
                numeric=sum(r['numeric'] for r in records), rssGB=peak / 1e9,
                cacheK=options.get('cache-type-k'), cacheV=options.get('cache-type-v'),
                mtp=('spec-type' in options), projector=('mmproj' in options),
                samples=len(stats), pressure=max(int(r[2]) for r in stats),
                elapsed=sum(times), allMedianMs=median(times), allP90Ms=times[26],
                perMinute=round(sum(scores)*60000/sum(times),2),
                control=model['info']['control'], serverName=model['light']['name'],
                records=records)


def compare(items):
    for group in ('Q4_K_M', 'Q8_0'):
        models = [r for r in items if r['quant']==group]
        if not models:
            continue
        common = [i for i in range(30) if all(r['records'][i]['ok'] for r in models)]
        for model in models:
            times = [model['records'][i]['ms'] for i in common]
            model.update(commonCount=len(times), medianMs=median(times) if times else 0,
                         common=[i+1 for i in common])
    return sorted(items, key=lambda x:(x['quant'], -x['matches'], x['medianMs'] if x['commonCount']>=5 else -x.get('perMinute',0), x['rssGB']))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('base',type=Path)
    parser.add_argument('--final',action='store_true')
    args=parser.parse_args()
    base=args.base
    pins=get(base/'pins.json')
    assert get(base/'tasks.json')==list(suite.tasks())
    items=[]
    for key,pin in pins.items():
        if not args.final and not (base/key/'done').exists():
            continue
        items.append(audit(base,key,pin))
    rows=compare(items)
    for x in rows:
        print(x['key'],x['matches'],x['scores'],x['commonCount'],x['medianMs'],x['allMedianMs'],
              round(x['rssGB']*1e9/2**30,2),x['pressure'],x['strict'],x['numeric'])
    if not args.final:
        return
    assert Counter(row['quant'] for row in rows)=={'Q4_K_M':12,'Q8_0':9}
    assert len({x['sha256'] for x in rows})==21
    assert len({x['name'] for x in rows})==12
    assert len({p['sha256'] for p in pins.values()} & set((base/'sha.log').read_text().split()))==21
    for i in range(30):
        assert len({x['records'][i]['textHash'] for x in rows})==1, ('prompt drift', i+1)
        assert len({tuple(x['records'][i]['functions']) for x in rows})==1, ('tool drift',i+1)
    (base/'results.json').write_text(json.dumps(rows,ensure_ascii=False,indent=2)+'\n')
    names=['name','size','quant','sha256','matches','medianMs','commonCount','perMinute','allMedianMs','rssGB','scores','templateErrors']
    with (base/'Light-30.csv').open('w',encoding='utf-8-sig',newline='') as stream:
        writer=csv.writer(stream)
        writer.writerow(['Modello','Formato','Taglia','Prove corrette','Casi comuni','Mediana comune ms',
                         'Mediana 30 ms','P90 30 ms','Risposte corrette al minuto','Picco RSS GiB',
                         *suite.GROUPS,'Errori del template','SHA-256'])
        for x in rows:
            writer.writerow([x['name'],x['quant'],x['size'],x['matches'],x['commonCount'],x['medianMs'] or '',
                             x['allMedianMs'],x['allP90Ms'],x['perMinute'],round(x['rssGB']*1e9/2**30,3),
                             *x['scores'],x['templateErrors'],x['sha256']])
    public=[{k:x[k] for k in names} for x in rows]
    (base/'public.json').write_text(json.dumps(public,ensure_ascii=False,indent=2)+'\n')


if __name__=='__main__':
    main()
