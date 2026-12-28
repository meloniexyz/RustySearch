import fs from 'node:fs'; import path from 'node:path'; import vm from 'node:vm';
const root = process.argv[2];
const quote = s => "'" + JSON.stringify(s).slice(1,-1).replace(/\\"/g,'"').replace(/'/g,"\\'").replace(/\u2028/g,'\\u2028').replace(/\u2029/g,'\\u2029') + "'";
const line = (src, name) => { const m = src.match(new RegExp(`^ *const ${name} = (?:/\\* \\d+ \\*/ )?(\\[.*\\]);$`, 'm')); if (!m) throw name; return [m[0], vm.runInNewContext(m[1])]; };
for (const world of ['main','isolated']) {
  const dir = path.join(root,'rulesets/scripting/scriptlet',world);
  for (const f of fs.readdirSync(dir)) {
    const p = path.join(dir,f); let s = fs.readFileSync(p,'utf8');
    if (f.startsWith('scriptlet-')) continue;
    const [hl,hns] = line(s,'scriptletHostnames'), [rl,refs] = line(s,'arglistRefs');
    if (hns.length!==refs.length || new Set(hns).size!==hns.length || hns.some(h=>/[\n =]/.test(h))) throw f+' hostnames';
    const a = s.indexOf(hl), b = s.indexOf('    const indicesFromHostname');
    s = s.slice(0,a) + `    const table = ${quote('\n'+hns.map((h,i)=>h+' '+refs[i]).join('\n')+'\n')};
    const collectRefs = hn => {
        const at = table.indexOf('\\n' + hn + ' ');
        if ( at === -1 ) { return; }
        const from = at + hn.length + 2;
        for ( const ref of JSON.parse(\`[\${table.slice(from, table.indexOf('\\n', from))}]\`) ) {
            todo.add(ref);
        }
    };
` + s.slice(b);
    const c = s.indexOf('    const indicesFromHostname'), d = s.indexOf('if ( $hasRegexes$ )');
    s = s.slice(0,c) + `    const refsFromHostname = (hnDetails, suffix = '') => {
        for ( const hn of hnDetails.hns ) { collectRefs(\`\${hn}\${suffix}\`); }
        if ( $hasEntities$ ) {
            for ( const en of hnDetails.ens ) { collectRefs(\`\${en}\${suffix}\`); }
        }
    };
    refsFromHostname(scriptletGlobals.origins[0]);
    if ( $hasAncestors$ ) {
        for ( const entry of scriptletGlobals.origins ) {
            if ( entry.i === 0 ) { continue; }
            refsFromHostname(entry, '>>');
        }
    }
}
` + s.slice(d);
    for (const n of ['arglists','args']) { const [l,v] = line(s,n); s = s.replace(l, () => `    const ${n} = JSON.parse(${quote(JSON.stringify(v))});`); }
    new vm.Script(s); fs.writeFileSync(p,s);
  }
}
