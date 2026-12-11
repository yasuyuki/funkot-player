"use strict";
function esc(value) {
  return String(value ?? "").replace(/[&<>"']/g, c => ({"&":"&amp;","<":"&lt;",">":"&gt;",'"':"&quot;","'":"&#39;"}[c]));
}
const $ = id => document.getElementById(id);
const keys = new Set(), selected = new Set();
const displayNames = new Map();
let index, candidates, matches, mode = "all", unset = false, selecting = false, limit = 80, detailId = null, textTerm = "";
let choiceLimit=24;
function rebuild(){
  const counts = new Map();
  index = allRows.map(row => {
    const values = new Set(names(row).map(name => {
      const key="tag:"+name.normalize("NFC").replace(/[A-Z]/g, c=>c.toLowerCase());
      displayNames.set(key,name);
      return key;
    }));
    const y = year(row);
    if(y !== null) values.add("year:" + y);
    for(const key of values) counts.set(key,(counts.get(key)||0)+1);
    return values;
  });
  candidates = [...counts].sort((a,b) => b[1]-a[1] || a[0].localeCompare(b[0],"ja"));
}
function valueOfKey(key){return displayNames.get(key) || key.slice(key.indexOf(":")+1)}
function label(key){return key.startsWith("year:") ? "制作年 " + key.slice(5) : "タグ「" + valueOfKey(key) + "」"}
function terms(){return [...keys].map(label).concat(unset?["制作年が未設定"]:[],textTerm?["文字「"+textTerm+"」"]:[])}
function showChoices(){
  const value = $("query").value.trim(), needle = value.toLocaleLowerCase();
  if(!value){$("choices").hidden=true;return}
  const found = candidates.filter(([key]) => !keys.has(key) && key.slice(key.indexOf(":")+1).toLocaleLowerCase().includes(needle));
  found.sort(([a],[b])=>Number(b.split(":").slice(1).join(":").toLowerCase()===needle)-Number(a.split(":").slice(1).join(":").toLowerCase()===needle));
  $("choices").innerHTML = '<button data-text><span class="kind">文字検索</span><b>'+esc(value)+'</b></button>'+found.slice(0,choiceLimit).map(([key,n])=>'<button data-key="'+esc(key)+'"><span class="kind">'+(key.startsWith("year:")?"制作年":"タグ")+'</span><b>'+esc(valueOfKey(key))+'</b><span class="n" title="ライブラリ全体">'+n.toLocaleString()+' 曲</span></button>').join("")+(found.length>choiceLimit?'<button data-more>次の候補を見る（全 '+found.length+' 件）</button>':'');
  $("choices").hidden=false;
}
function render(){
  const q = $("query").value.trim().toLowerCase();
  matches = allRows.filter(row=>{
    const titleArtist = (row.title+" "+row.artist).toLowerCase();
    if(!titleArtist.includes(q) || !titleArtist.includes(textTerm.toLowerCase()))return false;
    if(unset && (year(row)!==null || (row.pending && row.record.year.mode!=="unset")))return false;
    if(!keys.size)return true;
    const set=index[row.id];
    return mode==="all"?[...keys].every(k=>set.has(k)):[...keys].some(k=>set.has(k));
  });
  const chips = terms();
  $("conditions").textContent = chips.length ? "条件 "+chips.length : "条件";
  $("summary").hidden=!chips.length;
  $("summary").textContent=[...keys].map(label).join(mode==="all"?" ＋ ":" または ")+(unset?(keys.size?" ／ ":"")+"年未設定":"")+(textTerm?"　文字「"+textTerm+"」":"");
  $("count").textContent=matches.length.toLocaleString()+" 曲";
  $("selectRows").textContent=selecting?"選択を終了":"曲を選択";
  const visible=matches.filter(r=>selected.has(r.id));
  $("bulk").hidden=!selecting || !visible.length;
  $("bulk").textContent=visible.length+" 曲のタグ編集";
  $("rows").innerHTML=matches.slice(0,limit).map((r,i)=>'<div class="line">'+(selecting?'<label class="check"><input type="checkbox" data-pick="'+r.id+'" aria-label="'+esc(r.title+" "+r.format+" を選択")+'" '+(selected.has(r.id)?"checked":"")+'></label>':'')+'<button class="pick" data-id="'+r.id+'" aria-current="'+(r.id===detailId)+'"><span class="serial">'+String(i+1).padStart(2,"0")+'</span><span class="track"><b>'+esc(r.title||"曲名なし")+'</b><small>'+esc(r.artist||"アーティスト不明")+'</small></span><span class="rowmeta">'+esc(r.format)+'<br>'+esc(r.length)+'</span></button></div>').join("")+(matches.length>limit?'<button class="more" id="more">続きを表示</button>':"");
  if(!matches.length){
    const contradictory=mode==="all" && [...keys].filter(k=>k.startsWith("year:")).length>1;
    $("rows").innerHTML='<div class="empty"><h2>一致する曲がありません</h2><p>'+ (contradictory?"制作年は一曲につき一つです。年を一つ外すか「いずれか」に変更できます。":q?"文字検索は曲名・アーティストが対象です。年やタグは候補から選べます。":"条件を一つ外すと検索対象が広がります。")+'</p><button id="relax">'+(terms().length?"条件を見直す":"文字検索を解除")+'</button></div>';
  }
}
function changeQuery(){choiceLimit=24;limit=80;$("rows").scrollTop=0;showChoices();render()}
$("query").addEventListener("input",changeQuery);
function acceptChoice(button){
  if(button.hasAttribute("data-more")){
    const firstNew=choiceLimit;choiceLimit+=24;showChoices();
    $("choices").querySelectorAll("[data-key]")[firstNew]?.focus();return;
  }
  if(button.hasAttribute("data-key"))keys.add(button.dataset.key);
  else textTerm=$("query").value.trim();
  $("query").value="";
  $("choices").hidden=true;limit=80;$("rows").scrollTop=0;render();$("query").focus();
}
$("choices").onclick=e=>{const b=e.target.closest("button");if(b)acceptChoice(b)};
$("query").onkeydown=e=>{if(e.isComposing)return;if(e.key==="ArrowDown"&&!$("choices").hidden){e.preventDefault();$("choices").querySelector("button")?.focus()}if(e.key==="Enter" && $("query").value.trim()){e.preventDefault();acceptChoice($("choices").querySelector("[data-text]"))}if(e.key==="Escape")$("choices").hidden=true};
$("choices").onkeydown=e=>{const b=e.target.closest("button");if(e.key==="Escape"){$("choices").hidden=true;$("query").focus()}if(e.key==="ArrowDown"||e.key==="ArrowUp"){e.preventDefault();(e.key==="ArrowDown"?b?.nextElementSibling:b?.previousElementSibling||$("query"))?.focus()}};
document.addEventListener("focusin",e=>{if(e.target!==$("query")&&!$("choices").contains(e.target))$("choices").hidden=true});
function ruleView(){
  $("unset").checked=unset;
  $("ruleList").innerHTML=(textTerm?'<div class="ruleline"><span>文字「'+esc(textTerm)+'」</span><button data-remove-text>文字を外す</button></div>':'')+[...keys].map(key=>'<div class="ruleline"><span>'+esc(label(key))+'</span><button data-remove="'+esc(key)+'" aria-label="'+esc(label(key)+" を外す")+'">外す</button></div>').join("");
  $("done").textContent=matches.length.toLocaleString()+" 曲を見る";
}
$("conditions").onclick=()=>{ruleView();$("rules").showModal()};
$("ruleList").onclick=e=>{if(e.target.hasAttribute("data-remove-text")){textTerm="";render();ruleView();$("done").focus();return}if(e.target.dataset.remove){const i=[...$("ruleList").querySelectorAll("button")].indexOf(e.target);keys.delete(e.target.dataset.remove);render();ruleView();($("ruleList").querySelectorAll("button")[i]||$("done")).focus()}};
$("rules").onchange=e=>{if(e.target.name==="mode")mode=e.target.value;unset=$("unset").checked;render();ruleView()};
$("clear").onclick=()=>{keys.clear();textTerm="";unset=false;render();ruleView()};
$("done").onclick=()=>$("rules").close();
$("rules").onclose=()=>$("conditions").focus();
$("selectRows").onclick=()=>{selecting=!selecting;if(!selecting)selected.clear();render()};
$("bulk").onclick=()=>openEditor(matches.filter(r=>selected.has(r.id)),$("bulk"),()=>{rebuild();render();($("bulk").hidden?$("selectRows"):$("bulk")).focus()});
$("rows").onchange=e=>{if(e.target.dataset.pick!==undefined){const id=Number(e.target.dataset.pick);if(e.target.checked)selected.add(id);else selected.delete(id);render();$("rows").querySelector('[data-pick="'+id+'"]')?.focus()}};
$("rows").onclick=e=>{
  if(e.target.id==="relax"){if(terms().length)$("conditions").click();else{$("query").value="";changeQuery();$("query").focus()}return}
  if(e.target.id==="more"){const previous=limit;limit+=80;render();$("rows").querySelectorAll(".pick")[previous]?.focus();return}
  const b=e.target.closest("[data-id]");if(b)openDetail(Number(b.dataset.id));
};
const diagnosticNames={missing:"情報なし",invalid:"形式を確認",future:"未来の候補",conflict:"候補が不一致"};
function detailView(){
  const r=allRows[detailId], tags=names(r), y=year(r);
  const yearDisplay=y ?? (r.record.year.mode==="unset"?"未設定（固定）":r.pending?"読取中":diagnosticNames[r.diagnostic]||"未設定");
  const tagText=list=>list.map(t=>'<span>'+esc(t)+'</span>').join("");
  const copies=allRows.filter(other=>other.hash===r.hash).length;
  $("detail").innerHTML='<div class="detailbar"><span class="eyebrow">曲詳細</span><button id="back">一覧に戻る</button></div><h2 id="title" tabindex="-1">'+esc(r.title||"曲名なし")+'</h2><p class="credit">'+esc(r.artist||"アーティスト不明")+'</p><dl class="meta"><div><dt>長さ</dt><dd>'+esc(r.length)+'</dd></div><div><dt>形式</dt><dd>'+esc(r.format)+'</dd></div><div><dt>制作年</dt><dd>'+esc(yearDisplay)+'</dd></div></dl><div class="taghead"><h3>タグ <small>'+tags.length+'</small></h3><button id="edit">タグを編集</button></div><p class="tagtext">'+(tagText(tags.slice(0,6))||"タグなし")+'</p>'+(tags.length>6?'<details><summary>残り '+(tags.length-6)+' 件を見る</summary><p class="tagtext">'+tagText(tags.slice(6))+'</p></details>':'')+'<details><summary>ファイルと読み取り情報</summary><dl class="info"><dt>ファイル</dt><dd>'+esc(r.path)+'</dd><dt>同じ内容のファイル</dt><dd>'+copies+' 件 · '+esc(r.hash)+'</dd><dt>制作年の候補</dt><dd>'+esc((r.candidates||[]).join(" ／ ")||"候補なし")+'</dd><dt>タグの出所</dt><dd>'+ (tags.map(t=>esc(t)+"（"+(r.record.embedded.includes(t)?r.record.added.includes(t)?"両方":"埋め込み":"手動")+"）").join("、")||"なし")+'</dd></dl></details>';
  $("back").onclick=closeDetail;
  $("edit").onclick=()=>openEditor([r],$("edit"),()=>{rebuild();render();detailView();$("edit").focus()});
}
function openDetail(id){detailId=id;$("detail").hidden=false;detailView();render();$("detail").scrollTop=0;$("title").focus()}
function closeDetail(){const id=detailId;detailId=null;$("detail").hidden=true;render();($("rows").querySelector('[data-id="'+id+'"]')||$("query")).focus()}
document.addEventListener("keydown",e=>{if(e.key==="Escape" && detailId!==null && !document.querySelector("dialog[open]") && $("detail").contains(document.activeElement))closeDetail()});
rebuild();render();
