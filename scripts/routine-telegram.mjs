// Optional foreground bridge. No startup hook, webhook, token on argv or untrusted MCP text.
import { spawn as spawnProcess } from 'node:child_process'
import { randomUUID } from 'node:crypto'
import { open, readFile, rename } from 'node:fs/promises'
import { isAbsolute } from 'node:path'
import { createInterface } from 'node:readline'
import { setTimeout as delay } from 'node:timers/promises'
import { pathToFileURL } from 'node:url'
import { parseArgs } from 'node:util'

const validId = id => typeof id === 'string' && /^[A-Za-z0-9_-]{1,64}$/.test(id)
const positive = n => Number.isSafeInteger(n) && n > 0
function requireValid(value) {
  if (!value) throw new Error('Invalid configuration or response.')
}

export function cliOptions(args) {
  const { values, tokens } = parseArgs({args, tokens:true, options:{
    poll:{type:'boolean'}, 'user-id':{type:'string'}, 'routine-id':{type:'string'},
    host:{type:'string'}, 'offset-file':{type:'string'},
  }})
  const user = Number(values['user-id'])
  const routine = values['routine-id']
  const file = values['offset-file']
  const host = values.host
  requireValid(values.poll && tokens.length === 5 && positive(user) && String(user) === values['user-id'])
  requireValid(validId(routine) && isAbsolute(host) && isAbsolute(file))
  return {user, routine, file, host}
}

// The first session sets a lower time bound. Restarts keep it for unacknowledged updates.
export async function cursor({file, bot, routine, user}) {
  const binding = {bot, user, routine}
  let since = Math.floor(Date.now()/1000)
  async function save(offset) {
    const temp = file + '.' + randomUUID()
    const fd = await open(temp, 'wx', 0o600)
    try {
      await fd.writeFile(JSON.stringify({...binding, since, offset})+'\n')
      await fd.sync()
    } finally { await fd.close() }
    await rename(temp, file)
  }
  let offset = 0
  try {
    const row = JSON.parse(await readFile(file,'utf8'))
    requireValid(Object.keys(binding).every(k => row[k] === binding[k]))
    requireValid(positive(row.since) && (row.offset === 0 || positive(row.offset)))
    since = row.since
    offset = row.offset
  } catch (error) {
    if (error.code !== 'ENOENT') throw error
    await save(0)
  }
  return {since, offset, save}
}

export class Transport extends Error {}
async function retry(fn, sleep) {
  for (let n=0; ; n++) {
    try { return await fn() }
    catch (e) {
      if (!(e instanceof Transport) || n === 2) throw e
      await sleep(500 * (n+1))
    }
  }
}

export function telegram(token, request=fetch) {
  requireValid(typeof token === 'string' && /^[1-9]\d*:[A-Za-z0-9_-]+$/.test(token))
  return async (method, body) => {
    requireValid(method === 'getUpdates' || method === 'sendMessage')
    let response, data
    try {
      response = await request('https://api.telegram.org/bot'+token+'/'+method, {
        method:'POST', redirect:'error', signal:AbortSignal.timeout(method==='getUpdates'?35000:10000),
        headers:{'content-type':'application/json'}, body:JSON.stringify(body),
      })
      if (response.ok) data=await response.json()
    } catch { throw new Transport() } // The original exception can include the token URL.
    if (response.status >= 500) throw new Transport()
    requireValid(response.ok && data?.ok === true)
    return data.result
  }
}

// One short-lived, explicitly named client per command. No shell, inherited bot secret or logs.
export function mcp(host, {spawn=spawnProcess, env=process.env, timeout=15000}={}) {
  const childEnv = {}
  for (const key of ['HOME','USER','PATH','LANG','TMPDIR']) if (env[key]) childEnv[key]=env[key]
  return async (name, args) => {
    requireValid(name==='run_routine' || name==='list_routines')
    const child = spawn(host, ['mcp','--name','EarendelTelegram'], {
      env:childEnv, stdio:['pipe','pipe','ignore'],
    })
    const lines = createInterface({input:child.stdout})
    const replies = lines[Symbol.asyncIterator]()
    let timer
    const interrupted = new Promise((_,reject)=>{
      const stop=()=>reject(new Transport())
      timer=setTimeout(stop,timeout)
      for (const stream of [child,child.stdin,child.stdout,lines]) stream.on('error',stop)
    })
    let index=0
    async function rpc(method,params) {
      const id=++index
      child.stdin.write(JSON.stringify({jsonrpc:'2.0',id,method,params})+'\n')
      const line=await Promise.race([replies.next(),interrupted])
      if (line.done) throw new Transport()
      const reply=JSON.parse(line.value)
      requireValid(reply.jsonrpc==='2.0' && reply.id===id && reply.result && !reply.error)
      return reply.result
    }
    try {
      const protocolVersion='2025-06-18'
      const init=await rpc('initialize',{protocolVersion,capabilities:{},clientInfo:{name:'EarendelTelegram',version:'1'}})
      requireValid(init.protocolVersion===protocolVersion)
      child.stdin.write(JSON.stringify({jsonrpc:'2.0',method:'notifications/initialized'})+'\n')
      if (name==='run_routine') {
        // An older host could silently discard the id and enqueue twice on a retry.
        const { tools }=await rpc('tools/list',{})
        const run=tools.find(tool=>tool.name===name)
        requireValid(run?.inputSchema?.properties?.event_id?.type==='string')
      }
      const result=await rpc('tools/call',{name,arguments:args})
      if (result.isError===true) return null
      requireValid(result.isError===false && result.structuredContent)
      return result.structuredContent
    } finally {
      clearTimeout(timer)
      lines.close()
      child.stdin.end()
      child.kill()
    }
  }
}

function command(m,user,since) {
  if (m?.chat?.type!=='private' || m.chat.id!==user || m.from?.id!==user || m.from.is_bot!==false) return
  if (m.forward_origin || m.sender_chat || m.via_bot || m.business_connection_id || m.is_automatic_forward) return
  if (!positive(m.date) || m.date<since) return
  if (m.text==='/run' || m.text==='/status') return m.text
}

function notification(action, result, routine) {
  if (result===null) return 'Unavailable.'
  if (action==='/run') {
    requireValid(result.routine?.id===routine && typeof result.duplicate==='boolean')
    return result.duplicate ? 'Already received.' : 'Queued.'
  }
  const row=result.routines.find(r=>r.id===routine)
  if (!row) return 'Unavailable.'
  if (result.running===routine || (row.last_run?.outcome==='running' && row.last_run.session_id)) return 'Running.'
  if (result.starting===routine || row.pending) return 'Queued.'
  return row.enabled ? 'Idle.' : 'Paused.'
}

export async function pollOnce({user,routine,since,offset,save,call,api,sleep=delay}) {
  requireValid(positive(user) && validId(routine) && positive(since))
  const updates=await retry(()=>api('getUpdates',{offset,timeout:25,allowed_updates:['message']}),sleep)
  requireValid(Array.isArray(updates))
  for (const {update_id:id,message} of updates) {
    requireValid(Number.isSafeInteger(id) && id>=0 && positive(id+1))
    if (id<offset) continue
    const action=command(message,user,since)
    let text
    if (action) {
      const answer=await retry(()=>action==='/run'
        ? call('run_routine',{routine_id:routine,event_id:'tg_'+id})
        : call('list_routines',{}),sleep)
      text=notification(action,answer,routine)
    }
    // Persist only after the tool acknowledges (including a refusal) or the filter discards.
    offset=id+1
    await save(offset)
    if (text) {
      // sendMessage has no idempotency key. A lost notification must not replay the command.
      try { await api('sendMessage',{chat_id:user,text,disable_notification:true,protect_content:true}) }
      catch { /* best effort */ }
    }
  }
  return offset
}

export async function main(args) {
  const config=cliOptions(args)
  const token=process.env.TELEGRAM_BOT_TOKEN
  const api=telegram(token)
  const state=await cursor({...config,bot:token.split(':')[0]})
  const bridge={...config,...state,api,call:mcp(config.host)}
  for (;;) bridge.offset=await pollOnce(bridge)
}

if (process.argv[1] && import.meta.url===pathToFileURL(process.argv[1]).href) {
  main(process.argv.slice(2)).catch(()=>{
    console.error('Routine bridge stopped. Check local configuration, connectivity and Earendel approval.')
    process.exitCode=1
  })
}
