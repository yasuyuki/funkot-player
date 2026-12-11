"use strict";
// In-memory model of the schema-2 patch and compare-and-swap contract.
let syntheticRevision=1;
const keyOfTag = name=>name.trim().normalize("NFC").replace(/[A-Z]/g,c=>c.toLowerCase());
function createTagDraft(rows){
  const targets=Object.freeze(rows.slice());
  const identities=targets.map(({id,path,hash})=>({id,path,hash}));
  const operations=new Map();
  let baseline=new Map(targets.map(row=>[row.hash,structuredClone(row.record)]));
  let expectedRevision=syntheticRevision,yearMode="unchanged",yearValue="",fault="ok";
  const currentTargets=()=>identities.map(({id,path,hash})=>{
    const row=allRows[id];
    return row && hash && row.path===path && row.hash===hash ? row : null;
  });
  function reload(){
    const current=currentTargets();
    if(current.some(r=>!r))return "identity";
    baseline=new Map(current.map(row=>[row.hash,structuredClone(row.record)]));
    expectedRevision=syntheticRevision;
    if(fault==="stale")fault="ok";
    return "ok";
  }
  function stage(name,operation){
    name=name.trim().normalize("NFC");
    if(!name || [...name].length>128 || /\p{Cc}/u.test(name))return false;
    operations.set(keyOfTag(name),{name,operation});return true;
  }
  function projected(record){
    const result=structuredClone(record);
    for(const [key,{name,operation}] of operations){
      result.added=result.added.filter(t=>keyOfTag(t)!==key);
      result.suppressed=result.suppressed.filter(t=>keyOfTag(t)!==key);
      (operation==="add"?result.added:result.suppressed).push(name);
    }
    if(yearMode!=="unchanged")result.year=yearMode==="set"?{mode:"set",value:Number(yearValue)}:{mode:yearMode};
    return result;
  }
  function tagRows(){
    const list=new Map();
    for(const {hash} of identities){
      const record=projected(baseline.get(hash));
      const effective=new Map(names({record}).map(t=>[keyOfTag(t),t]));
      const suppressed=new Map(record.suppressed.map(t=>[keyOfTag(t),t]));
      const added=new Set(record.added.map(keyOfTag)), embedded=new Set(record.embedded.map(keyOfTag));
      for(const key of new Set([...effective.keys(),...suppressed.keys(),...operations.keys()])){
        const entry=list.get(key)||{name:effective.get(key)||suppressed.get(key)||operations.get(key).name,count:0,total:identities.length,suppressed:0,sources:new Set(),operation:operations.get(key)?.operation||null};
        if(effective.has(key)){entry.count++;entry.sources.add(embedded.has(key)?(added.has(key)?"両方":"埋め込み"):"手動")}
        if(suppressed.has(key)&&!effective.has(key))entry.suppressed++;
        list.set(key,entry);
      }
    }
    return [...list.values()].sort((a,b)=>a.name.localeCompare(b.name,"ja")).map(({sources,...entry})=>({...entry,source:[...sources].join("・")||"除外中"}));
  }
  function setFault(code){
    fault=code;
    if(code==="stale"){
      // Simulate a completed competing save, including an observable external change.
      const r=targets[0].record;
      if(!r.added.includes("別の編集で追加"))r.added.push("別の編集で追加");
      r.revision++;syntheticRevision++;
    }
    if(code==="identity"){
      const row=targets[0];
      row.hash="replacement-"+row.hash;
      row.record={embedded:[],added:[],suppressed:[],autoYear:null,year:{mode:"auto"},revision:0};
    }
  }
  function save(){
    if(currentTargets().some(r=>!r))return "identity";
    if(fault==="readonly"||fault==="failed")return fault;
    if(syntheticRevision!==expectedRevision)return "stale";
    if(yearMode==="set" && (!/^\d{4}$/.test(yearValue) || Number(yearValue)<1000))return "invalid";
    const updates=[];
    for(const [hash,previous] of baseline){
      const next=projected(previous);
      if(next.added.length>128||names({record:next}).length>128)return "invalid";
      const equalTags=(a,b)=>JSON.stringify([...a].sort())===JSON.stringify([...b].sort());
      if(JSON.stringify(next.year)!==JSON.stringify(previous.year)||!equalTags(next.added,previous.added)||!equalTags(next.suppressed,previous.suppressed))updates.push([targets.find(row=>row.hash===hash).record,next]);
    }
    if(!updates.length)return "noop";
    for(const [record,next] of updates)Object.assign(record,next,{revision:record.revision+1});
    syntheticRevision++;return "saved";
  }
  return {targets,tagRows,add:name=>stage(name,"add"),remove:name=>stage(name,"remove"),undo:name=>operations.delete(keyOfTag(name)),
    setYear(mode,value=""){yearMode=mode;yearValue=String(value)},get yearMode(){return yearMode},get yearValue(){return yearValue},
    changes(){const changes=[...operations.values()].map(({operation,name})=>(operation==="add"?"タグを追加: ":"タグを外す: ")+name);if(yearMode!=="unchanged")changes.push("制作年 → "+({auto:"自動",unset:"未設定に固定",set:yearValue}[yearMode]));return changes},
    save,reload,setFault,get fault(){return fault}
  };
}
