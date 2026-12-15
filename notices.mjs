// Run with Node after a change to Cargo.lock. Only reads the locked Windows
// dependency tree, not every unrelated platform in the Cargo registry.
import { execFileSync } from 'node:child_process';
import { readFileSync, readdirSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
const root = dirname(fileURLToPath(import.meta.url));
const target = 'x86_64-pc-windows-gnu';
const cargo = (...args) => execFileSync('cargo', [...args,'--offline','--locked'],
    {cwd:root, encoding:'utf8', maxBuffer:32*1024*1024});
const key = pkg => pkg.name+' v'+pkg.version;
const names = new Set(cargo('tree','--target',target,'-e','normal','--prefix','none',
    '--format','{p}').trim().split(/\r?\n/).map(s => s.split(' ').slice(0,2).join(' ')));
const crates = JSON.parse(cargo('metadata','--format-version','1','--filter-platform',target))
    .packages.filter(p => p.source && names.has(key(p))).sort((a,b)=>key(a).localeCompare(key(b)));
const read = path => readFileSync(path,'utf8').trim().replaceAll('\r\n','\n');
const groups = new Map();
function add(name,body){
    if(!body || body.includes('\0')) throw Error('Invalid license for '+name);
    if(!groups.has(body)) groups.set(body,new Set());
    groups.get(body).add(name);
}
const licenseOf = (pkg, file) => read(join(dirname(crates.find(c=>c.name===pkg).manifest_path),file));
const apache = licenseOf('winapi','LICENSE-APACHE');
const boost = licenseOf('error-code','LICENSE');
if (!apache.includes('Apache License') || !boost.includes('Boost Software License')) throw Error('Check license sources');
const index = [];
for (const pkg of crates) {
    const path = dirname(pkg.manifest_path);
    let files = readdirSync(path,{withFileTypes:true}).filter(e=>e.isFile() &&
        /^(licen[cs]e|notice|copyright|copying)([._-]|$)/i.test(e.name)).map(e=>e.name).sort();
    const name=key(pkg);
    index.push(name+'   |   '+pkg.license);
    if(!files.length){
        if(pkg.license==='BSL-1.0') add(name,boost);
        else if(/^(MIT OR Apache-2.0|MIT\/Apache-2.0)$/.test(pkg.license)) add(name,apache);
        else throw Error('Review license: '+name);
    }
    for (const file of files) add(name,read(join(path,file)));
}
const result = [
    'Click for Keeps  |  Windows x64  |  Third-party notices',
    '외부 글꼴 및 라이브러리의 저작권과 이용 조건',
    'The following terms apply to their respective components, not to the entire application.',
    'Where alternatives are offered, including both texts does not change the choice of license.',
    '',
    'NanumGothic Regular & Bold — distributed unmodified under the SIL Open Font License 1.1.',
    'https://github.com/google/fonts/tree/main/ofl/nanumgothic',
    read(join(root,'src','fonts','OFL.txt')), '',
    'Windows runtime dependencies (Cargo.lock)', ...index,
];
for (const [license,packages] of groups) {
    result.push('', '------------------------------------------------------------',
        [...packages].join(', '),'',license);
}
writeFileSync(join(root,'src','THIRD-PARTY-NOTICES.txt'),result.join('\n')+'\n','utf8');
console.log(crates.length+' dependency entries, '+groups.size+' license groups, 2 typefaces');
