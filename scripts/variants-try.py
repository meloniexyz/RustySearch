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
def light(u): subprocess.run(['node', 'scripts/lighten-try.mjs', str(u), 'plain'], check=True)
def hashed(u): subprocess.run(['node', 'scripts/lighten-try.mjs', str(u), 'hashed'], check=True)
def inert(u):
    # The same amount of text, but nothing to run.
    for f in u.glob(S + 'scriptlet/*/*.js'):
        f.write_text('void ' + chr(39) + 'x' * f.stat().st_size + chr(39) + ';')
def nomatch(u):
    # Loaded by the browser, never put into a page.
    p = u / 'js/scripting-manager.js'; s = p.read_text(encoding='utf-8')
    a = '        normalizeMatches(directive.matches);'
    assert s.count(a) == 1
    p.write_text(s.replace(a, "        directive.matches = [ 'https://nothing.invalid/*' ];"), encoding='utf-8', newline='\n')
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
for name, change in dict(small=light, hashed=hashed, inert=inert, nomatch=nomatch, noscriptlets=noscriptlets).items(): make(name, change)
