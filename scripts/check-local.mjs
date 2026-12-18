import { randomBytes } from 'node:crypto';
import { readFileSync,writeFileSync,chmodSync } from 'node:fs';
import { parseEnv } from 'node:util';

const file='.dev.vars';
let text;
try {text=readFileSync(file,'utf8');} catch(e) {
  if(e.code!=='ENOENT') throw e;
  text=readFileSync('.dev.vars.example','utf8');
}
const config=parseEnv(text);
if(!config.APP_TOKEN) {
  const token=randomBytes(32).toString('hex');
  if (/^APP_TOKEN=[ \t]*$/m.test(text)) text=text.replace(/^APP_TOKEN=[ \t]*$/m,'APP_TOKEN='+token);
  else if(!/^APP_TOKEN=/m.test(text)) text+='\nAPP_TOKEN='+token+'\n';
  else throw Error('APP_TOKEN satırının biçimini kontrol edin.');
  writeFileSync(file,text,{mode:0o600});
  chmodSync(file,0o600);
}
console.log('SPORTS_API_KEY:',config.SPORTS_API_KEY?.trim()?'tanımlı':'eksik');
console.log('APP_TOKEN:',parseEnv(text).APP_TOKEN?.length>=32?'tanımlı':'en az 32 karakter olmalı');
