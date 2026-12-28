import pathlib, shutil, subprocess
root = pathlib.Path('program')
S = 'rulesets/scripting/'
def make(name, *changes):
    shutil.copytree(root / 'full', root / name)
    for change in changes: change(root / name / 'ublock')
def empty(u, *globs):
    for g in globs:
        found = list(u.glob(g)); assert found, g
        for f in found: f.write_text('')
def noscriptlets(u): empty(u, S + 'scriptlet/*/*.js')
def nocss(u): empty(u, S + 'specific/*.js', 'js/scripting/css-specific.js', 'js/scripting/css-api.js', 'js/scripting/isolated-api.js')
def light(u): subprocess.run(['node', 'scripts/lighten-try.mjs', str(u)], check=True)
def late(u):
    p = u / 'js/background.js'; s = p.read_text(encoding='utf-8')
    a = '    if ( process.wakeupRun === false ) {\n        await startSession();'
    assert s.count(a) == 1
    s = s.replace(a, """    if ( process.wakeupRun === false ) {
        if ( process.firstRun === false && getCurrentVersion() === rulesetConfig.version ) {
            sessionAccessLevel({ accessLevel: 'TRUSTED_AND_UNTRUSTED_CONTEXTS' });
            await new Promise(resolve => setTimeout(resolve, 5000));
        }
        await startSession();""")
    p.write_text(s, encoding='utf-8', newline='\n')
make('late', late); make('light', light); make('noscriptlets', noscriptlets); make('nocss', nocss)
make('least', noscriptlets, nocss, late)
make('noext', lambda u: shutil.rmtree(u))
