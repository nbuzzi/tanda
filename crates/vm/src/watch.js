// Only with `tanda --watch`: asks the server for news, and lets the page follow what was saved.
(function(){
'use strict';
var last=null,box=null;
function scripts(page){return JSON.stringify([].map.call(page.scripts,function(s){return s.src||s.textContent;}));}
function say(text){
  if(!text){if(box)box.remove();box=null;return;}
  if(!box){
    box=document.createElement('pre');
    // Beside the body, which is compared with the new one.
    box.id='tanda-watch';
    box.style.cssText='position:fixed;z-index:2147483647;inset:auto 0 0 0;max-height:60vh;overflow:auto;margin:0;padding:1rem;background:#300;color:#fff;font:14px/1.4 ui-monospace,monospace;white-space:pre-wrap;text-align:left';
    document.documentElement.append(box);
  }
  box.textContent=text;
}
function page(){
  // With all of its parts at once
  var whole=new URL(location.href);
  whole.hash='';
  whole.searchParams.set('tanda-whole','1');
  return fetch(whole,{cache:'no-store',headers:{Accept:'text/html'}}).then(function(r){
    if(r.redirected||!/text\/html/.test(r.headers.get('content-type')))return location.reload();
    return r.text().then(function(html){
      var next=new DOMParser().parseFromString(html,'text/html');
      // Scripts of a page run once, so new ones need a new page.
      if(scripts(next)!==scripts(document)||next.head.innerHTML!==(page.head||document.head.innerHTML))return location.reload();
      if(document.dispatchEvent(new CustomEvent('tanda:page',{detail:html,cancelable:true})))location.reload();
    });
  });
}
page.head=document.head.innerHTML;
function files(now){
  for(var path in now)if(last.files[path]&&last.files[path]!==now[path]){
    var links=[].filter.call(document.querySelectorAll('link[rel~=stylesheet]'),function(l){return new URL(l.href).pathname===path;});
    if(!links.length)return location.reload();
    links.forEach(function(l){var u=new URL(l.href);u.searchParams.set('tanda',now[path]);l.href=u;});
  }
}
function look(){
  fetch('/.tanda/news',{cache:'no-store'}).then(function(r){return r.json();}).then(function(news){
    say(news.wrong);
    if(last){
      var again=news.run!==last.run;
      files(news.files);
      last=news;
      if(again)return page();
    }
    last=news;
  }).catch(function(){}).then(function(){setTimeout(look,400);});
}
look();
})();
