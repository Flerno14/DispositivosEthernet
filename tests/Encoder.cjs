// Teste de integração local. Requer Node.js 18+ e uma interface IPv4 ativa.
const http = require("node:http");
const {spawn} = require("node:child_process");
const {createInterface} = require("node:readline");
const assert = require("node:assert/strict");
const path = require("node:path");

async function test(arch) {
  const file = path.join(__dirname, "../pacote/DispositivosEthernet-6.16.3-"+arch+".exe");
  const proc = spawn(file,["--rede"],{windowsHide:true});
  const lines = createInterface({input:proc.stdout})[Symbol.asyncIterator]();
  const ask = async q => {
    proc.stdin.write(JSON.stringify(q)+"\n");
    return JSON.parse((await lines.next()).value);
  };
  let hits=0, ignore=false, last=[],legacy=false,failCaps=false,unqualified=0;
  const profile={Compression:"H.265",Width:1920,Height:1080,FPS:25,BitRate:2560,BitRateControl:"CBR"};
  const prefix="Encode[0].ExtraFormat[0].Video.";
  const server=http.createServer((req,res)=>{
    if(req.socket.remoteAddress!==req.socket.localAddress){res.writeHead(403);return res.end();}
    if(!req.headers.authorization){
      res.writeHead(401,{"WWW-Authenticate":'Digest realm="sim", nonce="abc123", qop="auth", algorithm=MD5'});
      return res.end();
    }
    const query=new URL(req.url,"http://localhost").searchParams;
    switch(query.get("action")){
    case "getSystemInfo":return res.end("serialNumber=SIM001\r\n");
    case "getConfigCaps":{
      if(failCaps){res.writeHead(403);return res.end();}
      if(legacy && query.has("channel")){res.writeHead(400);return res.end("Error");}
      if(!query.has("channel"))unqualified++;
      const caps={CompressionTypes:"H.264,H.265",ResolutionTypes:"1080P,720P",FPSMax:25,"CustomBitRateRange[0]":32,"CustomBitRateRange[1]":8192};
      return res.end(Object.entries(caps).map(([k,v])=>"caps[0].ExtraFormat[0].Video."+k+"="+v).join("\r\n"));
    }
    case "getConfig":return res.end("table.Encode[0].ExtraFormat[0].VideoEnable=true\r\n"+Object.entries(profile).map(([k,v])=>"table."+prefix+k+"="+v).join("\r\n"));
    case "setConfig":
      hits++;last=[];
      for(const [k,v] of query){
        if(k==="action")continue;
        assert(k.startsWith(prefix));
        last.push(k.slice(prefix.length));
        if(!ignore)profile[k.slice(prefix.length)]=v;
      }
      return res.end("OK");
    default:res.writeHead(400);res.end();
    }
  });
  try{
    const l=(await ask({op:"links"})).data.find(x=>x.up&&x.ip);
    assert(l);
    await new Promise((resolve,reject)=>server.once("error",reject).listen(0,l.ip,resolve));
    const base={op:"encoder_review",user:"tester",password:"simulated",mode:"web",local:l.ip,adapter:l.id,previous:l.ip,url:"http://"+l.ip+":"+server.address().port+"/",serial:"SIM001",stream:1};
    const read=await ask(base);
    assert(read.ok,read.error);
    assert.equal(unqualified,0);
    legacy=true;
    assert.deepEqual((await ask(base)).data.profile,read.data.profile);
    assert.equal(unqualified,1);
    failCaps=true;
    assert.equal((await ask(base)).ok,false);
    assert.equal(unqualified,1);
    failCaps=false;
    const before=read.data.profile.current;
    assert.deepEqual(before,{codec:"H.265",size:"1920x1080",fps:25,rate:2560});
    const next={codec:"H.264",size:"1280x720",fps:15,rate:1024};
    const write={...base,op:"encoder_apply",encoderBefore:before,encoderNext:next};
    for(const override of [{serial:"other"},{stream:2},{encoderBefore:next},{encoderNext:before},
      ...[{fps:26},{fps:0},{rate:8193},{rate:1},{size:"960x540"},{codec:"H.263"}].map(v=>({encoderNext:{...next,...v}}))]){
      const r=await ask({...write,...override});
      assert(!r.ok&&r.phase==="before_send");
    }
    assert.equal(hits,0);
    const result=await ask(write);
    assert(result.data?.confirmed,result.error);
    assert.deepEqual(result.data.profile.current,next);
    assert.equal(hits,1);
    assert.equal((await ask(write)).phase,"before_send");
    assert.equal(hits,1);
    const rateOnly={...write,encoderBefore:next,encoderNext:{...next,rate:1536}};
    ignore=true;
    assert.equal((await ask(rateOnly)).data.confirmed,false);
    assert.deepEqual(last,["BitRate"]);
    ignore=false;
    assert((await ask(rateOnly)).data.confirmed);
    assert.deepEqual(last,["BitRate"]);
    assert.equal(hits,3);
    assert((await ask({...write,encoderBefore:rateOnly.encoderNext,encoderNext:before})).data.confirmed);
    console.log(arch,"OK · CGI simulado, limites, identidade, concorrência, alterações parciais e releitura");
  }finally{server.close();proc.stdin.end();proc.kill();}
}
(async()=>{for(const arch of ["x64","x86"])await test(arch);})().catch(e=>{console.error(e);process.exitCode=1;});
