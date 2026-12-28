import fs from 'node:fs'; import path from 'node:path'; import vm from 'node:vm';
import {createRequire} from 'node:module';
const {transformSync} = createRequire(path.resolve('tools')+'/')('esbuild');
const [,, root, mode] = process.argv; const hashed = mode === 'hashed';
const HASH = `const key = name => {
    let a = 0x811c9dc5, b = 0x9e3779b9;
    for ( let i = 0; i < name.length; i++ ) {
        const c = name.charCodeAt(i);
        a = Math.imul(a ^ c, 0x01000193); b = Math.imul(b ^ c, 0x5bd1e995); b ^= b >>> 15;
    }
    a ^= a >>> 13; b ^= b >>> 11;
    let out = '';
    for ( const n of [ a, b ] ) { for ( let i = 0; i < 3; i++ ) { out += String.fromCharCode(48 + (n >>> i * 6 & 63)); } }
    return out;
};`;
const key = hashed ? vm.runInNewContext(`(()=>{${HASH} return key})()`) : x => x;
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
    const groups = new Map(); hns.forEach((h,i)=>groups.set(refs[i],[...groups.get(refs[i])??[],key(h)]));
    if (new Set(hns.map(key)).size !== hns.length) throw 'clash';
    const table = [...groups].map(([r,h])=>r+' '+h.join(' ')+' ').join('\n')+'\n';
    s = s.slice(0,a) + `    const table = ${quote('\n'+table)};
    ${hashed ? HASH : 'const key = name => name;'}
    const collectRefs = hn => {
        const at = table.indexOf(\` \${key(hn)} \`);
        if ( at === -1 ) { return; }
        const from = table.lastIndexOf('\\n', at) + 1;
        for ( const ref of JSON.parse(\`[\${table.slice(from, table.indexOf(' ', from))}]\`) ) {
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
  for (const f of fs.readdirSync(dir)) { const p = path.join(dir,f); const out = transformSync(fs.readFileSync(p,'utf8'), {minifyWhitespace: true, charset: 'utf8'}).code; new vm.Script(out); fs.writeFileSync(p, out); }
}
