import json, os, subprocess, sys, time, urllib.request

BATCHES = {
1:['sz-orm-adaptive','sz-orm-ai-designer','sz-orm-audit','sz-orm-auth','sz-orm-crypto','sz-orm-es','sz-orm-graph','sz-orm-grpc','sz-orm-health','sz-orm-limit','sz-orm-logger','sz-orm-lsp','sz-orm-masking','sz-orm-mqtt','sz-orm-n1-lint','sz-orm-postgis','sz-orm-rw','sz-orm-scheduler','sz-orm-search','sz-orm-sharding','sz-orm-sql-validator','sz-orm-storage','sz-orm-studio','sz-orm-timeseries','sz-orm-tracing','sz-orm-websocket'],
2:['sz-orm-anomaly','sz-orm-back','sz-orm-config','sz-orm-flamegraph','sz-orm-queue'],
3:['sz-orm-explain'],4:['sz-orm-macros'],5:['sz-orm-graphql'],6:['sz-orm-core'],
7:['sz-orm-actix','sz-orm-ai','sz-orm-ai-migration','sz-orm-axum','sz-orm-designer','sz-orm-mssql','sz-orm-observability','sz-orm-oracle','sz-orm-parallel','sz-orm-query-builder','sz-orm-stream'],
8:['sz-orm-diagnosis','sz-orm-lc','sz-orm-model-ops','sz-orm-nl-query','sz-orm-sqlx','sz-orm-vector','sz-orm-wasm'],
9:['sz-orm-advisor','sz-orm-agent','sz-orm-cabi','sz-orm-fusion','sz-orm-js','sz-orm-mcp','sz-orm-multimodal','sz-orm-python','sz-orm-swagger'],
10:['sz-orm-bench','sz-orm-cpp','sz-orm-dtx','sz-orm-go','sz-orm-governance','sz-orm-java'],
11:['sz-orm-batch','sz-orm-mig'],12:['sz-orm-cli']}
# js/python: crates.io already has 0.1.0 == local 0.1.0 -> skip (independent version line)
SKIP_ALREADY = {'sz-orm-js','sz-orm-python'}

def api_max(name):
    for attempt in range(3):
        try:
            req = urllib.request.Request(f'https://crates.io/api/v1/crates/{name}', headers={'User-Agent':'sz-orm-pub'})
            with urllib.request.urlopen(req, timeout=30) as r:
                return json.load(r)['crate']['max_version']
        except Exception as e:
            if attempt == 2: return f'API_ERR:{e}'
            time.sleep(20)

def publish(name):
    env = dict(os.environ)
    # tuna mirror index lags behind crates.io (missing freshly-published 11.0.0 deps);
    # use clean CARGO_HOME (direct index.crates.io + copied credentials) for packaging
    env['CARGO_HOME'] = r'C:\Users\ADMINI~1\AppData\Local\Temp\cargo-home'
    for attempt in range(1, 9):
        p = subprocess.run(['cargo','publish','-p',name,'--all-features','--allow-dirty','--registry','crates-io'],
                           capture_output=True, text=True, encoding='utf-8', errors='replace', env=env)
        out = (p.stdout or '') + (p.stderr or '')
        if p.returncode == 0:
            return ('published', out)
        if 'already exists' in out:
            return ('already', out)
        if '429' in out or 'too many requests' in out.lower():
            time.sleep(90); continue
        # network-ish error: retry ([92] HTTP/2 STREAM_CLOSED observed 3x on crates.io
        # upload channel during 17:11~18:16 peak; handle6 retry wordlist per handle5 handoff)
        if any(k in out.lower() for k in ['timeout','timed out','connection','network','[28]','[92]','stream error','stream closed','framing layer']):
            time.sleep(120); continue
        return ('failed', out)
    return ('failed3x', out)

start_batch = int(sys.argv[1]) if len(sys.argv) > 1 else 1
results = []
for b in range(start_batch, 13):
    print(f'===== BATCH {b} {time.strftime("%H:%M:%S")} =====', flush=True)
    for name in BATCHES[b]:
        if name in SKIP_ALREADY:
            print(f'{name} SKIP(indep-line)', flush=True)
            results.append((b, name, 'skip-indep')); continue
        v = api_max(name)
        if v == '11.0.0':
            print(f'{name} ALREADY(11.0.0)', flush=True)
            results.append((b, name, 'already')); continue
        if str(v).startswith('API_ERR'):
            print(f'{name} API_ERR {v} -- retry publish anyway', flush=True)
        status, out = publish(name)
        tail = out.strip().splitlines()[-1] if out.strip() else ''
        print(f'{name} {status} {tail}', flush=True)
        if status in ('failed','failed3x'):
            print(f'HARD-FAIL {name} batch {b}', flush=True)
            results.append((b, name, status))
            with open(r'D:\www\test\鲜视达\rust\sz-orm\ci\state\e5-publish-results.json','w',encoding='utf-8') as f:
                json.dump(results,f,ensure_ascii=False,indent=1)
            sys.exit(2)
        results.append((b, name, status))
        # post-publish API verify
        vv = api_max(name)
        print(f'  verify: {name} max_version={vv}', flush=True)
        time.sleep(3)
    with open(r'D:\www\test\鲜视达\rust\sz-orm\ci\state\e5-publish-results.json','w',encoding='utf-8') as f:
        json.dump(results,f,ensure_ascii=False,indent=1)
    print(f'--- batch {b} done, sleep 60', flush=True)
    time.sleep(60)
print('ALL-DONE', flush=True)
