import os, subprocess
env = dict(os.environ)
env['CARGO_HOME'] = r'C:\Users\ADMINI~1\AppData\Local\Temp\cargo-home'
p = subprocess.run(['cargo','login','--registry','crates-io'], capture_output=True, text=True,
                   encoding='utf-8', errors='replace', env=env, input='\n', timeout=60)
print('rc=', p.returncode)
print((p.stdout or '')[-800:])
print((p.stderr or '')[-800:])
