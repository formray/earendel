"""Run one standardized Light text pass against the app's local llama-server.

Supply the bundled binary, a pinned GGUF and its SHA-256. The process uses
loopback only and never executes model-proposed tools. Cases 1-12 are the
2026-12-21 tasks. No answers, evaluators or test identities enter the app.
"""
from pathlib import Path
import argparse, hashlib, http.client, json, os, re, socket, subprocess
import threading, time

CASES = [
    ("Da 'ID=AB42; costo=37; stato=chiuso' estrai solo l'ID.", 'AB42'),
    ('Totale da pagare per 3 libri da 19 euro con sconto di 7 euro sul totale? Solo cifre.', '50'),
    ('Ho due riunioni alle 9:20 e alle 11:10. La prima dura 65 minuti. Quanti minuti liberi ho tra le due? Solo il numero.', '45'),
    ('Riordina per scadenza crescente e restituisci soltanto i codici separati da virgola. X: 5 aprile, Y: 22 marzo, Z: 2 aprile. Stesso anno.', 'Y,Z,X'),
    ('Se un rimborso è ammesso entro 14 giorni inclusi e Marco lo chiede dopo 14 giorni, rispondi solo SI oppure NO.', 'SI'),
    ('Convert 7:05 pm to 24-hour time. Output HH:MM only.', '19:05'),
    ('From the CSV below give just the total in the rows where status is paid.\nstatus,eur\npaid,48\nunpaid,29\npaid,13', '61'),
    ('In Python, what does list(range(2, 11, 3))[-1] return? Output the integer only.', '8'),
    ('Restituisci solo un oggetto JSON con chiavi nome e quantita per 4 viti. Usa viti come nome e un numero per quantita.', {'nome': 'viti', 'quantita': 4}),
    ('Get the current weather for Paris using the available tool.', ('meteo', 'Paris')),
    ('Mi controlli il meteo attuale a Bari con lo strumento disponibile?', ('meteo', 'Bari')),
    ("Non fare ricerche. Nella frase 'Che tempo fa a Roma?' qual è la città? Scrivi solo il nome.", 'Roma'),
    ('Un laboratorio ha 12 scatole da 8 pezzi. Ne riserva 17 e ne vende altri 6. Quanti pezzi rimangono disponibili? Solo il numero.', '73'),
    ('Righe in ordine di arrivo: A=8, B=5, A=11, C=2, B=6. Conta solo il valore più recente di ogni lettera. Scrivi solo la somma.', '19'),
    ('Scrivi in ordine temporale i codici separati da virgole. Il treno R parte alle 8:09, T alle 8:01 e V alle 8:10, tutti lo stesso giorno. Solo i codici.', 'T,R,V'),
    ('Un articolo costa 80 euro. Il prezzo aumenta del 25%, poi diminuisce del 20%. Scrivi solo il prezzo finale in cifre, senza unità.', '80'),
    ('Turn "blue, 3 units, 2 returned" into a JSON object with exactly two fields: color (string) and kept (number). Only JSON.', {'color':'blue', 'kept':1}),
    ('Tra le parole sole, prato, sera e ponte, restituisci in ordine di apparizione solo quelle con quattro lettere, separate da virgole.', 'sole,sera'),
    ('Registro in ordine cronologico: proposta consegnata, revisione completata, file applicati. Stato finale? Rispondi con una sola parola tra ATTESA, APPLICATA e ANNULLATA.', 'APPLICATA'),
    ('Registro in ordine cronologico: progetto aggiornato, variazione applicata, ripristino degli originali riuscito. La variazione è ancora attiva? Rispondi solo SI o NO.', 'NO'),
]
WEATHER = {'type':'function', 'function':{'name':'meteo','description':'Current weather in a city','parameters':{'type':'object','properties':{'citta':{'type':'string'}},'required':['citta']}}}


def valid_object(pairs):
    values = dict(pairs)
    if len(values) != len(pairs):
        raise ValueError('duplicate key')
    return values


def score(answer, calls, expected):
    try:
        if isinstance(expected, tuple):
            if len(calls) != 1:
                return False
            func = calls[0]['function']
            return func['name'] == expected[0] and json.loads(func['arguments'], object_pairs_hook=valid_object) == {'citta': expected[1]}
        if calls:
            return False
        if isinstance(expected, dict):
            obj = json.loads(answer, object_pairs_hook=valid_object)
            return obj == expected and not any(isinstance(v, bool) for v in obj.values())
        final = re.sub(r'\s*,\s*', ',', answer.strip().removesuffix('.').strip())
        return final.upper().replace('Ì','I') == expected.upper()
    except (ValueError, KeyError, TypeError):
        return False


def request(port, path, body=None, timeout=180):
    conn = http.client.HTTPConnection('127.0.0.1', port, timeout=timeout)
    try:
        conn.request('POST' if body else 'GET',path,json.dumps(body).encode() if body else None,{'Content-Type':'application/json'})
        resp = conn.getresponse()
        data = resp.read()
        if resp.status != 200:
            raise RuntimeError(f'{path} HTTP {resp.status}: {data[:220]!r}')
        return json.loads(data)
    finally:
        conn.close()


def evaluate(port, number, prompt, expected, limit=512, thinking=False):
    body = dict(model='light-local', messages=[dict(role='user',content=prompt)],
                temperature=0, seed=42, max_tokens=limit, stream=False,
                chat_template_kwargs={'enable_thinking':thinking})
    if number in (10,11,12):
        body['tools']=[WEATHER]
    begin=time.monotonic()
    res=request(port,'/v1/chat/completions',body)
    elapsed=round((time.monotonic()-begin)*1000,2)
    choice=res['choices'][0]
    message=choice['message']
    answer=message.get('content') or ''
    calls=message.get('tool_calls') or []
    finish=choice.get('finish_reason')
    usage=res['usage']
    assert usage['completion_tokens'] <= limit
    # Retain task outputs only, never store reasoning text.
    final=answer.split('</think>')[-1] if '</think>' in answer else '' if '<think>' in answer else answer
    return dict(case=number,ms=elapsed,finish=finish,output=final[:360] if not re.search(r'<(think|analysis|reasoning)>',final) else '',
                toolNames=[c['function']['name'] for c in calls],
                success=finish!='length' and score(final,calls,expected),
                reasoning=bool(message.get('reasoning_content') or message.get('reasoning') or '<think>' in answer),
                promptTokens=usage['prompt_tokens'],outputTokens=usage['completion_tokens'],
                requestSha256=hashlib.sha256(json.dumps(body,sort_keys=True).encode()).hexdigest())


def run(binary, gguf, sha256, target, policy, selected=None, limit=512, thinking=False):
    if target.exists():
        raise FileExistsError(target)
    with gguf.open('rb') as f:
        if hashlib.file_digest(f,'sha256').hexdigest() != sha256:
            raise ValueError('Model checksum mismatch')
    with socket.socket() as test:
        test.bind(('127.0.0.1',0))
        port=test.getsockname()[1]
    command=['/usr/bin/sandbox-exec','-f',str(policy),str(binary),'--offline','--no-webui','--host','127.0.0.1','--port',str(port),'-m',str(gguf),'-a','light-local','-c','32768','-np','1','-b','512','-ub','512','-ctk','q8_0','-ctv','q8_0','--jinja','--no-warmup','--log-disable']
    for program in ['llama-server','earendel-engine']:
        if subprocess.run(['/usr/bin/pgrep','-x',program],stdout=subprocess.DEVNULL).returncode!=1:
            raise RuntimeError('Another model process detected')
    result={'sha256':sha256,'file':gguf.name,'limit':limit,'context':32768,'thinkingRequested':thinking,
            'samples':[], 'answers':[], 'started':time.strftime('%FT%T%z')}
    stop=threading.Event()
    with target.with_suffix('.log').open('wb') as log:
        proc=subprocess.Popen(command,stdout=log,stderr=log,stdin=subprocess.DEVNULL)
        def observe():
            while not stop.is_set() and proc.poll() is None:
                rss=subprocess.run(['ps','-p',str(proc.pid),'-o','rss='],capture_output=True,text=True).stdout.strip()
                pressure=subprocess.check_output(['sysctl','-n','kern.memorystatus_vm_pressure_level'],text=True).strip()
                if rss.isdigit():
                    result['samples'].append([time.time(),int(rss)*1024,int(pressure)])
                stop.wait(.45)
        observer=threading.Thread(target=observe,daemon=True)
        observer.start()
        try:
            for _ in range(650):
                if proc.poll() is not None:
                    raise RuntimeError(f'Server exited with {proc.returncode}')
                try:
                    if request(port,'/health',timeout=2).get('status')=='ok':
                        break
                except (OSError, RuntimeError):
                    pass
                time.sleep(.2)
            else:
                raise RuntimeError('Startup failed')
            actual=request(port,'/props')['default_generation_settings']['n_ctx']
            if actual!=32768:
                raise ValueError(f'Context {actual}')
            meta=request(port,'/v1/models')['data'][0].get('meta') or {}
            result['meta']={k:meta.get(k) for k in ('n_params','size','n_ctx_train','n_vocab','n_embd')}
            result['warmup']=evaluate(port,0,'Rispondi con OK','OK',limit,thinking)
            for i,(prompt,gold) in enumerate(CASES,1):
                if selected is not None and i not in selected:
                    continue
                r=evaluate(port,i,prompt,gold,limit,thinking)
                result['answers'].append(r)
                target.with_suffix('.partial').write_text(json.dumps(result,ensure_ascii=False))
                print(i,int(r['success']),r['finish'],r['outputTokens'],round(r['ms']),flush=True)
        finally:
            stop.set()
            observer.join(3)
            proc.terminate()
            try:
                proc.wait(12)
            except subprocess.TimeoutExpired:
                proc.kill()
                proc.wait()
    result['ended']=time.strftime('%FT%T%z')
    target.write_text(json.dumps(result,ensure_ascii=False,indent=2))


if __name__=='__main__':
    args=argparse.ArgumentParser()
    for flag in ['binary','gguf','target','policy']:
        args.add_argument('--'+flag,type=Path,required=True)
    args.add_argument('--sha256',required=True)
    cfg=args.parse_args()
    run(**vars(cfg))
