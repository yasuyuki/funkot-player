/* global createTagDraft, esc, year */
"use strict";
(() => {
  const dialog=document.getElementById("editor");
  const field=id=>dialog.querySelector("#editor-"+id);
  let draft, opener, onClose, limit;
  dialog.setAttribute("aria-labelledby","editor-title");
  dialog.innerHTML=`<header><span class="eyebrow">タグ編集</span><h2 id="editor-title"></h2><p id="editor-summary" class="muted"></p></header>
  <section id="editor-body"><label for="editor-add">タグを探す・追加する</label>
  <div class="entry"><input id="editor-add" type="search" autocomplete="off" placeholder="タグ名"><button id="editor-add-button">追加</button></div>
  <div class="taglist" id="editor-tags"></div>
  <details id="editor-year-panel"><summary id="editor-year-summary"></summary><label>年の扱い <select id="editor-mode"><option value="unchanged">変更しない</option><option value="auto">自動取得</option><option value="set">年を指定</option><option value="unset">未設定に固定</option></select></label>
  <label id="editor-value-wrap" hidden>制作年 <input id="editor-year" inputmode="numeric" maxlength="4" placeholder="例 2015"></label><p id="editor-diagnostics" class="muted"></p></details>
  <details id="editor-experiments"><summary>試作の保存条件</summary><div id="editor-faults"></div></details>
  </section><footer><div id="editor-changes"></div><div id="editor-status" role="status"></div>
  <button id="editor-reload" hidden>タグを再読込</button><div class="actions"><button id="editor-cancel">取消</button><button id="editor-save" class="primary">保存</button></div></footer>`;
  const faultLabels={ok:"通常",stale:"別の編集が先に保存",identity:"ファイル差し替え",readonly:"読み取り専用",failed:"書き込み失敗"};
  field("faults").innerHTML=Object.entries(faultLabels).map(([k,v])=>'<button data-fault="'+k+'">'+v+'</button>').join("");
  const statusNames={invalid:"保存できません。制作年は 1000〜9999、タグは一曲128件までです。",noop:"変更はありません。",stale:"別の編集が先に保存されました。下書きを残して最新のタグを読み込めます。",identity:"対象ファイルの内容が変わりました。この下書きは適用できません。",readonly:"読み取り専用です。下書きを保持しています。",failed:"書き込みに失敗しました。下書きは残っています。"};
  function printTags(){
    const text=field("add").value.trim().toLocaleLowerCase();
    const tags=draft.tagRows().filter(t=>!text || t.name.toLocaleLowerCase().includes(text));
    const bulk=draft.targets.length>1;
    field("add-button").disabled=!text;
    field("tags").innerHTML=tags.slice(0,limit).map(t=>{
      const action=t.operation?"undo":t.count?"remove":"add";
      const verb=t.operation?"戻す":t.count?(bulk?"全曲から外す":"外す"):"復元";
      const mixed=bulk && t.count>0 && t.count<t.total && !t.operation;
      const countText=bulk?t.count+" / "+t.total+" 曲":t.operation==="add"?"追加予定":t.operation==="remove"?"除外予定":t.count?"":"除外中";
      const button=(op,label)=>'<button data-op="'+op+'" data-name="'+esc(t.name)+'" aria-label="'+esc(t.name+" を"+label)+'">'+label+'</button>';
      return '<div class="edit-tag"><div><b>'+esc(t.name)+'</b> <small>'+countText+'</small></div><div>'+ (mixed?button("add","全曲に追加"):"")+button(action,verb)+'</div></div>';
    }).join("")+(tags.length>limit?'<button id="editor-more">残り '+(tags.length-limit)+' 件を見る</button>':"")+
    (!tags.length?'<p class="muted">'+(text?"一致するタグがありません":"タグなし")+'</p>':"");
  }
  function printChanges(){
    const changes=draft.changes();
    field("changes").innerHTML=changes.length?'<strong>保存する変更</strong><ul>'+changes.map(x=>'<li>'+esc(x)+'</li>').join("")+'</ul>':"";
    field("save").disabled=draft.fault==="readonly";
  }
  function printYear(){
    const rows=draft.targets;
    const describe=r=>{
      if(r.record.year.mode==="unset")return "未設定に固定";
      if(r.record.year.mode==="set")return year(r)+"（手動）";
      if(r.pending)return "読取中";
      return year(r)===null?"未設定（自動）":year(r)+"（自動）";
    };
    const distinct=[...new Set(rows.map(describe))];
    field("year-summary").textContent="制作年　"+(distinct.length===1?distinct[0]:"曲により異なる");
    const diagnostic={missing:"候補なし",invalid:"解釈できない値",future:"未来の日付",conflict:"同順位の年が不一致"};
    field("diagnostics").textContent=rows.filter(r=>r.diagnostic||r.candidates.length).map(r=>(rows.length>1?(r.title||"曲名なし")+" · ":"")+(diagnostic[r.diagnostic]||"候補")+"　"+r.candidates.join(" ／ ")).join("　");
  }
  function close(saved){
    dialog.close();
    const focus=opener,callback=onClose;draft=null;
    if(focus?.isConnected)focus.focus({preventScroll:true});
    callback(saved);
  }
  field("add").oninput=()=>{limit=8;printTags()};
  field("add").onkeydown=e=>{if(!e.isComposing&&e.key==="Enter"){e.preventDefault();field("add-button").click()}};
  field("add-button").onclick=()=>{
    if(!draft.add(field("add").value)){field("status").textContent="タグ名は制御文字を含まない128文字以内で入力してください。";return}
    field("add").value="";field("status").textContent="";printTags();printChanges();field("add").focus();
  };
  field("tags").onclick=e=>{
    const b=e.target.closest("button");if(!b)return;
    if(b.id==="editor-more"){const previous=limit;limit+=24;printTags();field("tags").querySelectorAll(".edit-tag")[previous]?.querySelector("button")?.focus();return}
    draft[b.dataset.op](b.dataset.name);printTags();printChanges();
    const next=[...field("tags").querySelectorAll("[data-name]")].find(el=>el.dataset.name===b.dataset.name);
    (next||field("add")).focus();
  };
  function changeYear(){
    draft.setYear(field("mode").value,field("year").value);
    field("value-wrap").hidden=draft.yearMode!=="set";
    printChanges();
  }
  field("mode").onchange=changeYear;field("year").oninput=changeYear;
  field("faults").onclick=e=>{
    const code=e.target.dataset.fault;if(!code)return;
    draft.setFault(code);
    for(const b of field("faults").children)b.setAttribute("aria-pressed",String(code===b.dataset.fault));
    field("status").textContent=code==="readonly"?statusNames.readonly:"";
    printChanges();
  };
  field("save").onclick=()=>{
    const result=draft.save();
    if(result==="saved"){close(true);return}
    field("status").textContent=statusNames[result];field("reload").hidden=result!=="stale"&&result!=="identity";
  };
  field("reload").onclick=()=>{
    const result=draft.reload();field("status").textContent=result==="ok"?"最新のタグを読み込みました。下書きを確認して保存できます。":statusNames.identity;
    field("reload").hidden=result==="ok";printTags();printYear();printChanges();
  };
  field("cancel").onclick=()=>close(false);
  dialog.oncancel=e=>{e.preventDefault();close(false)};
  window.openEditor=(rows,trigger,callback)=>{
    if(!rows.length)return;
    draft=createTagDraft(rows);opener=trigger;onClose=callback;limit=8;
    field("title").textContent=rows.length===1?(rows[0].title||"曲名なし"):rows.length+" 曲を一括編集";
    const records=new Set(rows.map(r=>r.hash)).size;
    const copies=rows.length===1?allRows.filter(r=>r.hash===rows[0].hash).length:0;
    field("summary").textContent=(rows.length===1?(rows[0].artist||"アーティスト不明")+" · "+rows[0].format+(copies>1?" · 同内容の "+copies+" ファイルで共有":""):"表示中に選択した "+rows.length+" 曲 · 保存対象 "+records+" 音源")+"。変更はプレイヤー内に保存します。";
    field("add").value="";field("mode").value="unchanged";field("year").value="";field("value-wrap").hidden=true;
    field("year-panel").open=false;field("experiments").open=false;field("reload").hidden=true;field("status").textContent="";
    for(const b of field("faults").children)b.setAttribute("aria-pressed",String(b.dataset.fault==="ok"));
    field("add-button").textContent=rows.length>1?"全曲に追加":"追加";
    printTags();printYear();printChanges();dialog.showModal();field("body").scrollTop=0;field("add").focus();
  };
})();
