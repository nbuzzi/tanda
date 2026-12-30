// The script of a page: sends clicks, forms and typing to an @action, and puts what comes back into the page.
// Lines that begin with // and spaces in front of a line are left out before it is sent.
(function(){
'use strict';
// Of each field that was sent, its value then, the number of the request, and whether it was sent while somebody works on it.
var turn=0,sent=new WeakMap(),answering=Infinity,waiting=new Map();
var island='data-tanda-island',fields=/^(INPUT|TEXTAREA|SELECT)$/;

// Puts `to` in the place of `from` and changes only what is different, so that the focus, the place in the text, what is being typed and
// what a person has opened stay as they are.
function morph(from,to){
  if(from.nodeType!==to.nodeType||from.nodeName!==to.nodeName||(from.nodeType===1&&key(from)!==key(to))){from.replaceWith(to);return to;}
  if(from.nodeType!==1){if(from.nodeValue!==to.nodeValue)from.nodeValue=to.nodeValue;return from;}
  if(from.hasAttribute('data-tanda-keep')&&to.hasAttribute('data-tanda-keep'))return from;
  var field=fields.test(from.nodeName)&&from.type!=='file',before=field&&now(from),was=field&&sent.get(from),typed=false;
  // What a newer request took along is not known to this answer. What changed since a request left belongs to the person, and so does
  // what differs from what the page gave and was never sent. An answer to typing that says nothing about a text leaves it.
  if(was)typed=was.turn>answering||before!==was.value||was.typing&&silent(to);
  else if(field)typed=before!==first(from);
  var i,a,all=from.attributes;
  for(i=all.length;i--;){
    a=all[i];
    // Who opened it was the person who reads.
    if(!to.hasAttribute(a.name)&&!(a.name==='open'&&from.nodeName==='DETAILS'))from.removeAttribute(a.name);
  }
  all=to.attributes;
  for(i=0;i<all.length;i++){a=all[i];if(from.getAttribute(a.name)!==a.value)from.setAttribute(a.name,a.value);}
  if(from.nodeName==='TEMPLATE')from.innerHTML=to.innerHTML;
  else children(from,to);
  if(field){
    if(was&&was.turn<=answering)sent.delete(from);
    fill(from,typed?before:first(to));
  }
  return from;
}
function silent(field){return !ticks(field)&&(field.nodeName==='INPUT'&&!field.hasAttribute('value')||field.nodeName==='TEXTAREA'&&!field.textContent);}
function key(node){return node.nodeType===1&&(node.id||node.getAttribute('data-key'))||null;}
// What is in a field, and what was in it when the page came. They differ when somebody typed there. What was sent with the action and not
// changed since is the past, so the answer decides about it.
function options(field){return [].slice.call(field.options);}
function now(field){
  if(field.nodeName==='SELECT')return JSON.stringify(options(field).filter(function(o){return o.selected;}).map(function(o){return o.value;}));
  return ticks(field)?String(field.checked):field.value;
}
function ticks(field){return field.type==='checkbox'||field.type==='radio';}
function first(field){
  if(ticks(field))return String(field.defaultChecked);
  if(field.nodeName==='TEXTAREA'||field.nodeName==='INPUT'&&field.value===field.defaultValue)return field.defaultValue;
  if(field.nodeName==='INPUT'){
    // A slider or a color has a value also when the page gives none.
    var fresh=document.createElement('input');
    [].forEach.call(field.attributes,function(a){fresh.setAttribute(a.name,a.value);});
    return fresh.value;
  }
  var all=options(field),those=all.filter(function(o){return o.defaultSelected;});
  if(!field.multiple)those=those.length?those.slice(-1):all.filter(function(o){return !o.disabled;}).slice(0,1);
  return JSON.stringify(those.map(function(o){return o.value;}));
}
function fill(field,what){
  if(now(field)===what)return;
  if(field.nodeName==='SELECT'){
    what=JSON.parse(what);
    var those=options(field).filter(function(o){return what.indexOf(o.value)>=0;});
    if(field.multiple||those.length)options(field).forEach(function(o){o.selected=those.indexOf(o)>=0;});
    return;
  }
  if(ticks(field))field.checked=what==='true';
  else field.value=what;
}

function children(from,to){
  var keyed=new Map(),wanted=new Set(),n,k;
  for(n=to.firstChild;n;n=n.nextSibling){k=key(n);if(k)wanted.add(k);}
  for(n=from.firstChild;n;n=n.nextSibling){k=key(n);if(k&&wanted.has(k))keyed.set(k,n);}
  var at=from.firstChild,next=to.firstChild,same;
  while(next){
    n=next;next=n.nextSibling;k=key(n);
    if(k){
      same=keyed.get(k);keyed.delete(k);
      if(same&&same.nodeName===n.nodeName){
        if(same===at)at=at.nextSibling;
        else if(from.moveBefore&&from.isConnected)from.moveBefore(same,at);
        else from.insertBefore(same,at);
        morph(same,n);
      }else from.insertBefore(n,at);
      continue;
    }
    // Without a key, the next one of the same kind is the same one.
    while(at&&key(at)&&!keyed.has(key(at)))at=drop(from,at);
    if(at&&!key(at)&&at.nodeType===n.nodeType&&at.nodeName===n.nodeName){same=at;at=at.nextSibling;morph(same,n);}
    else from.insertBefore(n,at);
  }
  while(at)at=drop(from,at);
}
function drop(from,node){var next=node.nextSibling;from.removeChild(node);return next;}

function same(a,b){return a.id?a.id===b.id:a.hasAttribute(island)&&a.getAttribute(island)===b.getAttribute(island);}
function swap(target,html){
  var whole=/^\s*<(!doctype|html)[\s>]/i.test(html),part,it;
  if(whole){
    // Of a whole page it takes the part that has the same name.
    part=new DOMParser().parseFromString(html,'text/html');
    it=[].find.call(part.querySelectorAll('[id],['+island+']'),function(e){return same(target,e);});
    if(!it){document.title=part.title||document.title;target=document.body;it=part.body;}
    return morph(target,document.adoptNode(it));
  }
  part=document.createElement('template');
  part.innerHTML=html.trim();
  part=document.adoptNode(part.content);
  it=part.firstElementChild;
  // Without a target, a part with an id goes to its place.
  if(target===document.body&&it&&it.id)target=document.getElementById(it.id)||target;
  if(it&&same(target,it)){
    // What stands beside it comes along.
    while(it.nextSibling)target.after(part.lastChild);
    return morph(target,it);
  }
  children(target,part);
  return target;
}
function place(el){
  var name=el.getAttribute('data-tanda-target');
  return name&&document.querySelector(name)||el.closest('['+island+']')||document.body;
}
function tell(el,name,detail){return el.dispatchEvent(new CustomEvent('tanda:'+name,{bubbles:true,cancelable:true,detail:detail}));}
// An answer to a request that was sent before the one that this part of the page shows.
function late(node,mine){
  for(;node;node=node.parentElement)if(node.tandaTurn>mine)return true;
  return false;
}
function send(el,action,data,those,typing){
  var target=place(el),mine=++turn;
  those.forEach(function(field){sent.set(field,{value:now(field),turn:mine,typing:typing});});
  el.setAttribute('aria-busy','true');
  fetch(action,{method:'POST',headers:{'Content-Type':'application/json','X-Tanda-Action':'1'},body:JSON.stringify(data)}).then(function(r){
    if(!r.ok&&r.status!==422)throw new Error('HTTP '+r.status);
    if(r.redirected){location.assign(r.url);return null;}
    return r.text();
  }).then(function(html){
    // An answer that comes after one that was asked for later is out of date.
    if(html===null||late(target,mine))return;
    if(!target.isConnected){
      target=place(el);
      if(late(target,mine))return;
    }
    target.tandaTurn=mine;
    el.removeAttribute('aria-busy');
    answering=mine;
    try{target=swap(target,html);}finally{answering=Infinity;}
    target.tandaTurn=mine;
    // Who is typing stays where they are.
    var wrong=!typing&&target.querySelector('[aria-invalid="true"]');
    if(wrong)wrong.focus();
    tell(target,'update',{action:action});
  }).catch(function(error){
    if(tell(el,'error',{action:action,error:error}))console.error('tanda action failed:',error);
  }).finally(function(){el.removeAttribute('aria-busy');});
}
function marked(el){
  var data=Object.create(null);
  for(var k in el.dataset)if(!/^tanda(Action|Event|Target)$/.test(k))data[k]=el.dataset[k];
  return data;
}
function put(data,name,value){data[name]=name in data?[].concat(data[name],value):value;}
function entries(data,form,submitter){
  var seen=Object.create(null);
  new FormData(form,submitter).forEach(function(v,k){
    // A field of the form is said instead of a data- attribute with its name.
    if(!seen[k])delete data[k];
    seen[k]=true;
    put(data,k,String(v));
  });
  return data;
}
function inside(form){return [].filter.call(form.elements,function(f){return fields.test(f.nodeName);});}
// on:input and on:change. On a form all of its fields are sent, and elsewhere the one that changed, with the data- attributes.
function hear(e,kind,wait){
  var field=e.target,el=field&&fields.test(field.nodeName)&&field.type!=='file'&&field.closest('[data-tanda-event="'+kind+'"]');
  if(!el)return;
  var whole=el.tagName==='FORM',of=whole?el:field;
  function go(){
    waiting.delete(of);
    if(!of.isConnected)return;
    var data=marked(el);
    if(whole)entries(data,of);
    else if(of.name){
      delete data[of.name];
      if(of.nodeName==='SELECT')options(of).forEach(function(o){if(o.selected)put(data,of.name,o.value);});
      else if(!ticks(of)||of.checked)data[of.name]=of.value;
    }
    send(el,el.getAttribute('data-tanda-action'),data,whole?inside(of):[of],true);
  }
  if(waiting.has(of))clearTimeout(waiting.get(of).timer);
  if(wait)waiting.set(of,{timer:setTimeout(go,wait),go:go});
  else go();
}
// The letters of a word that is still being put together, as for Japanese, are not sent.
function typing(e){if(!e.isComposing)hear(e,'input',300);}
document.addEventListener('input',typing);
document.addEventListener('compositionend',typing);
document.addEventListener('change',function(e){hear(e,'change',0);});
document.addEventListener('click',function(e){
  var el=e.target&&e.target.closest('[data-tanda-action]');
  if(!el||el.tagName==='FORM'||(el.getAttribute('data-tanda-event')||'click')!=='click')return;
  e.preventDefault();
  send(el,el.getAttribute('data-tanda-action'),marked(el),[]);
});
document.addEventListener('submit',function(e){
  var form=e.target&&e.target.closest('form[data-tanda-action]');
  if(!form)return;
  var kind=form.getAttribute('data-tanda-event')||'submit';
  // Enter in a form that only listens sends what waits, and does not load the page again.
  var listens=(kind==='input'||kind==='change')&&!form.hasAttribute('action');
  if(kind!=='submit'&&!listens)return;
  e.preventDefault();
  waiting.forEach(function(one,of){
    if(!form.contains(of))return;
    clearTimeout(one.timer);
    // A submit sends all of it anyway.
    if(listens)one.go();
    else waiting.delete(of);
  });
  if(listens)return;
  var data=entries(Object.create(null),form,e.submitter);
  send(form,form.getAttribute('data-tanda-action'),data,inside(form));
});
// Parts of a page that come later stand behind it, as templates. Each goes between the two comments that have its number.
function part(it){
  var number=it.getAttribute('data-tanda-part'),walk=document.createTreeWalker(document.body,128),from,to;
  while(walk.nextNode()){
    if(walk.currentNode.data==='tanda-later '+number)from=walk.currentNode;
    if(walk.currentNode.data==='/tanda-later '+number)to=walk.currentNode;
  }
  it.remove();
  if(!from||!to)return;
  var around=from.parentNode;
  if(it.hasAttribute('data-tanda-failed'))return tell(around,'error',{action:location.pathname,error:new Error('a part of the page failed')});
  while(from.nextSibling!==to)from.nextSibling.remove();
  to.before(document.adoptNode(it.content));
  from.remove();to.remove();
  tell(around,'update',{action:location.pathname});
}
function parts(){[].forEach.call(document.querySelectorAll('template[data-tanda-part]'),part);}
if(document.readyState==='loading'){
  var watch=new MutationObserver(function(all){
    // The last one may not be whole yet: what is behind it says that it is.
    [].forEach.call(document.querySelectorAll('template[data-tanda-part]'),function(it){if(it.nextSibling)part(it);});
  });
  watch.observe(document.body,{childList:true});
  document.addEventListener('DOMContentLoaded',function(){watch.disconnect();parts();});
}
// Who has a newer version of the whole page gives it here: `tanda --watch` does, when a file was changed.
document.addEventListener('tanda:page',function(e){swap(document.body,e.detail);e.preventDefault();});
})();
