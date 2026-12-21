// Called only in the isolated world of Arc's own app-mode browser window.
// The host supplies a closed set of operations. No page text is evaluated.
(options => {
  "use strict";
  const {op, origin, item, value, top} = options;
  if (op === "snapshot") globalThis.arcRead = null;
  if (location.origin !== origin || !document.body || document.readyState === "loading")
    return {error: "Page still loading or outside this session."};
  const clean = s => String(s || "").replace(/\s+/g, " ").trim();
  const shown = el => el.getClientRects().length && getComputedStyle(el).visibility === "visible" &&
    !el.closest('[hidden],[inert],[aria-hidden=true]');
  const frame = el => {
    const b = el.getBoundingClientRect();
    const x = Math.max(0, b.left), y = Math.max(0, b.top);
    return [x, y, Math.min(innerWidth, b.right) - x, Math.min(innerHeight, b.bottom) - y];
  };
  const page = () => ({viewport: [innerWidth, innerHeight], height: document.scrollingElement.scrollHeight,
    y: scrollY, url: location.href});
  const sensitive = e => /passw|one-time|credit.card|cc-|cvv|secret|token|\botp\b/i.test(
    [e.autocomplete, e.name, e.id, e.placeholder, e.getAttribute("aria-label")].join(" "));
  if (options.afterLogin && (location.search || location.hash || new URL(location.href).username || new URL(location.href).password ||
      [...document.querySelectorAll("input,textarea")].some(e => shown(e) && (e.type === "password" || sensitive(e))))) {
    return {error: "Finish sign-in and return to the requested page first."};
  }
  const label = e => clean(e.getAttribute("aria-label") || e.labels?.[0]?.innerText ||
    (e.tagName === "SELECT" ? "" : e.innerText) || e.placeholder || e.title ||
    (e.type === "submit" || e.type === "button" ? e.value : "") || e.name || e.id).slice(0,180);
  function controls() {
    const out = [];
    for (const e of document.querySelectorAll("a[href],button,input,textarea,select,summary,[role=button],[role=tab],[role=link],[role=checkbox]")) {
      if (!shown(e) || e.matches(':disabled,[aria-disabled=true]') || sensitive(e)) continue;
      if (e.tagName === "INPUT" && !/^(?:text|number|search|radio|checkbox|submit|button|email|tel|date|time|url)$/.test(e.type)) continue;
      const link = e.closest("a[href]");
      const base = document.querySelector("base[target]")?.target || "_self";
      const target = link?.target || e.formTarget || e.form?.target || base;
      const action = e.hasAttribute("formaction") ? e.formAction : e.form?.action;
      if (target.toLowerCase() !== "_self") continue;
      if (link && (link.origin !== origin || link.hasAttribute("download"))) continue;
      if (action) {
        try { if (new URL(action, location.href).origin !== origin) continue; }
        catch { continue; }
      }
      const kind = link ? "link" : e.tagName === "SELECT" ? "select" :
        e.matches("textarea,input:not([type=submit],[type=button],[type=checkbox],[type=radio])") ? "field" :
        e.type === "checkbox" || e.type === "radio" ? e.type : "button";
      const field = {id:out.length+1,kind,label:label(e)};
      if (kind === "select") field.options = Array.from(e.options, o => clean(o.text)).slice(0,120);
      if (kind === "select" || kind === "field") field.value = String(e.value).slice(0,250);
      if (kind === "checkbox" || kind === "radio") field.checked = e.checked;
      const state = e.getAttribute("aria-selected") || e.getAttribute("aria-expanded") || e.getAttribute("aria-pressed");
      if (state) field.state = state;
      out.push({e,field,identity: JSON.stringify([field,link?.href,e.id,e.name,action,e.formMethod,e.form?.method,target])});
      if (out.length > 200) break;
    }
    return out;
  }
  // Keep the frame out of the model's snapshot. Only the pointer needs it.
  const outer = () => [window.screenX,window.screenY,window.outerWidth,window.outerHeight];
  if (op === "read") {
    scrollTo({top,behavior:"instant"});
    const p = page();
    const x = Math.round(p.viewport[0]*0.5);
    const y = Math.round(p.viewport[1]*0.48);
    const el = document.elementFromPoint(x,y);
    const rect = el && frame(el);
    return {...p,outer:outer(),rect:rect && rect[2]>0 && rect[3]>0 ? rect : [x,y,1,1]};
  }
  if (op === "snapshot") {
    if ([...document.querySelectorAll('input[type=password],input[autocomplete=one-time-code]')].some(shown))
      return {...page(),signIn:true,text:"Sign in",controls:[]};
    const current = options.afterLogin ? [] : controls();
    const articles = "article,[role=article],[itemprop=comment],.comment";
    const by = "[rel=author],[itemprop=author],.author,.username,[data-author]";
    const body = "[itemprop=articleBody],[itemprop=text],.comment-body,.post-content,.entry-content,.body,.content";
    const posts = [];
    const elements = [...document.querySelectorAll(articles)].filter(shown);
    const own = (e,q) => [...e.querySelectorAll(q)].find(c=>c.closest(articles)===e && shown(c));
    for (const el of elements) {
      const part = own(el, body) || (el.nextElementSibling?.matches(body) && shown(el.nextElementSibling) ? el.nextElementSibling : null);
      const parent = el.parentElement?.closest(articles);
      const author = own(el,by);
      if (!part || !(author || el.id || el.hasAttribute("data-author"))) continue;
      const text = clean(part.innerText);
      const post = {id:el.id || "",author:clean(author?.innerText || el.dataset.author).slice(0,100),
        parent:parent?.id || "",text};
      if (text) posts.push(post);
    }
    // Preserve visible text outside article bodies (including a separately hosted lead).
    const raw = document.body.innerText.trim();
    const structured = posts.length > 1 && posts.length === elements.length;
    const head = structured ? raw.split(posts[0].text.slice(0,48))[0].slice(0,1200) : "";
    const text = structured ? head : raw;
    const result = {...page(),title:document.title, text, posts:structured ? posts : [],
      controls:current.slice(0,200).map(x=>x.field), controlsLimited:current.length>200};
    if (!current.length && !posts.length &&
        [...document.querySelectorAll('body[aria-busy=true],main[aria-busy=true],[role=main][aria-busy=true],[role=status][aria-busy=true]')].some(shown))
      result.busy = true;
    if (JSON.stringify(result).length > 500000) return {error:"Page too long to pass to the model intact."};
    current.focus = document.activeElement;
    globalThis.arcRead = current;
    return result;
  }
  const last = globalThis.arcRead?.[item-1];
  if (op === "typing") {
    const field = last?.e;
    if (!field?.isConnected || document.activeElement !== field || field.readOnly || field.disabled ||
        field.type !== last.inputType || sensitive(field) || location.href !== last.url)
      return {error:"Focus changed during typing. Input stopped."};
    return {ok:true};
  }
  const current = options.afterLogin ? [] : controls();
  const target = current[item-1];
  // Never identify a replacement by its number alone. Both snapshots must
  // have one matching label/kind, identical identity and unchanged focus.
  const unambiguous = () => {
    const unique = list => list.length <= 200 && list.filter(t =>
      t.field.kind === last.field.kind && t.field.label === last.field.label).length === 1;
    return (op === "reveal" || op === "preflight") && last && target && last.field.label &&
      last.identity === target.identity && target.e.isConnected &&
      document.hasFocus() && globalThis.arcRead.focus === document.activeElement &&
      unique(globalThis.arcRead) && unique(current);
  };
  if (!last || !target || target.e !== last.e || target.identity !== last.identity || !target.e.isConnected) {
    const error = "Control changed. Read the updated page before acting.";
    if (unambiguous() && !last.e.isConnected && target.e !== last.e)
      return {error, url:location.href, retry:"replaced"};
    return {error};
  }
  const el = target.e;
  if (op === "reveal") el.scrollIntoView({block:"center",inline:"nearest",behavior:"instant"});
  const rect = frame(el);
  const [x,y,w,h] = rect;
  const hit = document.elementFromPoint(x+w/2,y+h/2);
  if (w<=0 || h<=0 || !(hit===el || el.contains(hit))) return {error:"Control is obscured."};
  if (op === "preflight" && rect.some((n,i)=>n!==options.rect[i])) {
    const error = "The control moved. Refresh before retrying.";
    return unambiguous() ? {error, url:location.href, retry:"moved"} : {error};
  }
  if (op === "focus") {
    if (target.field.kind!=="field" || document.activeElement!==el || el.readOnly)
      return {error:"Field did not receive focus."};
    if (typeof el.select === "function") el.select();
    last.inputType = el.type;
    last.url = location.href;
  }
  if (op==="select") {
    if (target.field.kind!=="select") return {error:"Not a select control."};
    const matches = Array.from(el.options).filter(o=>!o.disabled &&
      (clean(o.text).toLowerCase()===clean(value).toLowerCase() || o.value===value));
    if(matches.length!==1) return {error:"Option absent or ambiguous."};
    el.focus();
    el.selectedIndex=matches[0].index;
    for(const event of ["input","change"]) el.dispatchEvent(new Event(event,{bubbles:true}));
  }
  return {...page(),outer:outer(),rect};
})
