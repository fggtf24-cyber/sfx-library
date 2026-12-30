// Release metadata is signed locally. Only the public key belongs in Git.
const fs = require('node:fs'), crypto = require('node:crypto'), path = require('node:path');
const dir = path.join(require('node:os').homedir(), '.sfx-library-signing');
const key = path.join(dir,'update-key.pem'), pub = 'src/update-key.bin';
const version = fs.readFileSync('Cargo.toml','utf8').match(/^version = "([^"]+)"/m)[1];
const mode = process.argv[2];
if (mode === 'init') {
  if (fs.existsSync(pub)) throw Error('A public key already exists. Restore its private key instead of replacing it.');
  fs.mkdirSync(dir,{recursive:true,mode:0o700});
  const pair = crypto.generateKeyPairSync('ed25519');
  fs.writeFileSync(key,pair.privateKey.export({format:'pem',type:'pkcs8'}),{mode:0o600,flag:'wx'});
  fs.writeFileSync(pub,Buffer.from(pair.publicKey.export({format:'jwk'}).x,'base64url'),{flag:'wx'});
  process.exit();
}
const publicKey = crypto.createPublicKey({key:{kty:'OKP',crv:'Ed25519',x:fs.readFileSync(pub).toString('base64url')},format:'jwk'});
const hash = (data,algo='sha256',enc='hex')=>crypto.createHash(algo).update(data).digest(enc);
function asset(name) {
  const b=fs.readFileSync(path.join('dist',name));
  return {name,size:b.length,sha256:hash(b)};
}
const data = {version,windows:asset('SFXLibrary-'+version+'-win-x64.exe'),macos:asset('SFXLibrary-'+version+'-mac-arm64.zip'),setup:asset('SFXLibrary-'+version+'-Setup.exe')};
const message=Buffer.from(JSON.stringify(data));
const signature=crypto.sign(null,message,fs.readFileSync(key));
if(!crypto.verify(null,message,publicKey,signature)) throw Error('Signing key does not match the application');
fs.writeFileSync('dist/latest-rust.json', JSON.stringify({payload:message.toString('base64'),signature:signature.toString('base64')})+'\n');
const setup=fs.readFileSync(path.join('dist',data.setup.name));
fs.copyFileSync(path.join('dist',data.setup.name),'dist/SFXLibrary-Setup.exe');
const sha=hash(setup,'sha512','base64');
fs.writeFileSync('dist/latest.yml',[
 'version: '+version,'files:','  - url: SFXLibrary-Setup.exe','    sha512: '+sha,'    size: '+setup.length,
 'path: SFXLibrary-Setup.exe','sha512: '+sha,'releaseDate: '+JSON.stringify(new Date().toISOString()),''
].join('\n'));
console.log(JSON.stringify(data,null,2));
const {buildBlockMap}=require('app-builder-lib/out/targets/blockmap/blockmap');
buildBlockMap('dist/SFXLibrary-Setup.exe','gzip','dist/SFXLibrary-Setup.exe.blockmap')
  .then(()=>console.log('Electron blockmap ready'))
  .catch(error=>{console.error(error);process.exitCode=1;});
