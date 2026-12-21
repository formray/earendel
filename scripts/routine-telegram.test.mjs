import test from 'node:test'
import assert from 'node:assert/strict'
import { EventEmitter } from 'node:events'
import { PassThrough } from 'node:stream'
import { mkdtemp, readFile, rm, stat } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { cliOptions, cursor, mcp, pollOnce, telegram, Transport } from './routine-telegram.mjs'

const user = 412
const routine = 'r_ab-1'
const host = '/stub/earendel-host'
const token = '12345:dummy_secret'
const secret = 'never send project, notes, request, token or output'
const message = { text: '/run', from: { id: user, is_bot: false }, chat: { id: user, type: 'private' }, date: 101 }
const update = (id, patch = {}) => ({ update_id: id, message: { ...message, ...patch } })
const result = { routine: { id: routine, request: secret }, duplicate: false }

function scenario(updates) {
  const events = []
  const s = {
    user, routine, events, since: 100, offset: 1, sleep: async () => {},
    async api(method, body) {
      events.push([method, body])
      return method === 'getUpdates' ? updates : {}
    },
    async call(name, args) {
      events.push([name, args])
      return result
    },
    async save(offset) { events.push(['save', offset]) },
  }
  return s
}

test('explicit poll switch and a single local binding are mandatory', () => {
  const args = ['--user-id','412','--routine-id',routine,'--host',host,'--offset-file','/stub/state']
  const parse = (...rest) => cliOptions([...args,...rest])
  assert.throws(() => parse())
  assert.throws(() => parse('--poll','--token',token))
  assert.throws(() => parse('--poll','--routine-id','other'))
  assert.equal(parse('--poll').user, user)
  for (const [i,value] of [[1,'0'],[1,'123e2'],[3,'../etc'],[5,'relative'],[7,'']]) {
    assert.throws(() => cliOptions([...args.with(i,value),'--poll']))
  }
})

test('only exact direct commands in the selected private chat reach MCP', async () => {
  const invalid = [
    { from: { id: 1, is_bot: false } }, { from: { id: user, is_bot: true } },
    { chat: { id: 2, type: 'private' } }, { chat: { id: user, type: 'group' } },
    { forward_origin: {} }, { via_bot: {} }, { sender_chat: {} }, { business_connection_id:'x' },
    { text:'/run extra' }, { text:'/run\n' }, { text:'/status@bot' }, { text:secret },
    { text: undefined, caption:'/run' }, { date:99 },
  ].map((patch,i) => update(i+1,patch))
  const s = scenario([...invalid, {update_id:30, edited_message:message}, update(31)])
  assert.equal(await pollOnce(s),32)
  assert.deepEqual(s.events.filter(([op]) => !['save','getUpdates'].includes(op)), [
    ['run_routine',{routine_id:routine,event_id:'tg_31'}],
    ['sendMessage',{chat_id:user,text:'Queued.',disable_notification:true,protect_content:true}],
  ])
  assert.deepEqual(s.events.at(-2), ['save',32])
})

test('lost reply retries the same event, then confirms an existing receipt once', async () => {
  const s = scenario([update(10),update(10)])
  const calls = []
  s.call = async (name,args) => {
    calls.push(args.event_id)
    if (calls.length === 1) throw new Transport()
    return {...result, duplicate:true}
  }
  assert.equal(await pollOnce(s),11)
  assert.deepEqual(calls,['tg_10','tg_10'])
  assert.deepEqual(s.events.map(([op]) => op), ['getUpdates','save','sendMessage'])
  assert.equal(s.events.at(-1)[1].text, 'Already received.')
})

test('no cursor advance or later commands on exhausted retries or malformed acknowledgement', async () => {
  for (const value of [null, {routine:{id:routine}}, {...result,routine:{id:'other'}}]) {
    const s = scenario([update(10),update(11)])
    let n=0
    s.call = async () => { n++; if (!value) throw new Transport(); return value }
    await assert.rejects(pollOnce(s))
    assert.equal(n,value ? 1 : 3)
    assert.equal(s.events.length,1)
  }
})

test('status ignores unrelated projects, private details and notification failure', async () => {
  for (const [data,expected] of [
    [{running:routine},'Running.'], [{starting:routine},'Queued.'],
    [{running:'someone-else'},'Idle.'], [{enabled:false},'Paused.'], [{pending:{}},'Queued.'],
  ]) {
    const s=scenario([update(7,{text:'/status'})])
    s.call=async (name,args) => {
      assert.equal(name,'list_routines')
      assert.deepEqual(args,{})
      return {...data,routines:[{id:'other',request:secret},{id:routine,enabled:true,...data,notes:secret}]}
    }
    const api=s.api
    s.api=async (...args) => {const response=await api(...args); if(args[0]==='sendMessage') throw new Transport(); return response}
    assert.equal(await pollOnce(s),8)
    assert.deepEqual(s.events.map(([op])=>op),['getUpdates','save','sendMessage'])
    assert.equal(s.events.at(-1)[1].text,expected)
    assert.ok(!JSON.stringify(s.events).includes(secret))
  }
})

test('cursor is private, atomic and bound to the same bot, user and routine', async t => {
  const dir=await mkdtemp(join(tmpdir(),'earendel-tg-test-'))
  t.after(() => rm(dir,{recursive:true}))
  const file=join(dir,'cursor')
  const config={file,bot:'12345',user,routine}
  const initial=await cursor(config)
  assert.equal(initial.offset,0)
  await initial.save(28)
  const restored=await cursor(config)
  assert.equal(restored.offset,28)
  assert.equal(restored.since,initial.since)
  assert.equal((await stat(file)).mode & 0o777,0o600)
  assert.ok(!(await readFile(file,'utf8')).includes(token))
  for (const patch of [{bot:'other'}, {user:1},{routine:'other'}]) await assert.rejects(cursor({...config,...patch}))
})

test('Bot API uses fixed HTTPS endpoint, JSON, no redirects and sanitized errors', async () => {
  const s=scenario([])
  let attempts=0
  s.api=telegram(token,async (url,options)=>{
    attempts++
    assert.equal(url,'https://api.telegram.org/bot'+token+'/getUpdates')
    assert.equal(options.redirect,'error')
    assert.equal(options.method,'POST')
    assert.deepEqual(JSON.parse(options.body),{offset:1,timeout:25,allowed_updates:['message']})
    assert.ok(options.signal)
    if (attempts===1) throw new Error(url)
    return {ok:true,json:async()=>({ok:true,result:[]})}
  })
  assert.equal(await pollOnce(s),1)
  assert.equal(attempts,2)
  const api=telegram(token,async()=>({ok:false,status:401,json:async()=>({description:token})}))
  await assert.rejects(api('getUpdates',{}), e=>!String(e).includes(token) && !(e instanceof Transport))
})

function fakeHost(kind='ok') {
  const calls=[]
  let killed=false
  const spawn=(path,args,options)=>{
    assert.equal(path,host)
    assert.deepEqual(args,['mcp','--name','EarendelTelegram'])
    assert.equal(options.stdio[2],'ignore')
    assert.ok(!JSON.stringify(options.env).includes(token))
    const child=Object.assign(new EventEmitter(),{
      stdin:new PassThrough(), stdout:new PassThrough(), kill(){killed=true; child.stdout.end()},
    })
    child.stdin.on('data',line=>{
      const req=JSON.parse(line.toString())
      calls.push(req)
      if (!req.id || kind==='stall') return
      const schema={properties:{event_id:kind==='legacy'?undefined:{type:'string'}}}
      const responses={
        initialize:{protocolVersion:'2025-06-18'},
        'tools/list':{tools:[{name:'run_routine',inputSchema:schema}]},
        'tools/call':kind==='deny'?{isError:true,content:[{text:secret}]}:{isError:false,structuredContent:result},
      }
      child.stdout.write(JSON.stringify({jsonrpc:'2.0',id:req.id,result:responses[req.method]})+'\n')
    })
    return child
  }
  return {calls,run:mcp(host,{spawn,env:{TELEGRAM_BOT_TOKEN:token,OTHER:token},timeout:100}),killed:()=>killed}
}

test('stdio handshake, scoped call, private errors, old hosts and timeouts', async () => {
  for (const kind of ['ok','deny','legacy','stall']) {
    const peer=fakeHost(kind)
    const s=scenario([update(7)])
    s.call=peer.run
    if (kind==='ok'||kind==='deny') {
      assert.equal(await pollOnce(s),8)
      assert.deepEqual(peer.calls.map(r=>r.method),['initialize','notifications/initialized','tools/list','tools/call'])
      assert.deepEqual(peer.calls.at(-1).params,{name:'run_routine',arguments:{routine_id:routine,event_id:'tg_7'}})
      assert.equal(s.events.at(-1)[1].text,kind==='ok'?'Queued.':'Unavailable.')
      assert.ok(!JSON.stringify(s.events).includes(secret))
    } else {
      await assert.rejects(pollOnce(s))
      assert.ok(!peer.calls.some(r=>r.method==='tools/call'))
      assert.equal(s.events.length,1)
      if (kind==='stall') assert.equal(peer.calls.length,3)
    }
    assert.ok(peer.killed())
  }
})

test('after a local save failure the same command is retried and no early receipt leaks', async () => {
  const s=scenario([update(9)])
  const first=new Set()
  s.call=async (_,args)=>{
    const duplicate=first.has(args.event_id)
    first.add(args.event_id)
    return {...result, duplicate}
  }
  await assert.rejects(pollOnce({...s,save:async()=>{throw new Error('disk full')}}))
  assert.deepEqual(s.events.map(([op])=>op),['getUpdates'])
  assert.equal(await pollOnce(s),10)
  assert.deepEqual([...first],['tg_9'])
  assert.equal(s.events.at(-1)[1].text,'Already received.')
})

test('status retains an in-flight session from storage and ignores notes', async () => {
  const s=scenario([update(11,{text:'/status'})])
  s.call=async()=>({routines:[{id:routine,enabled:true,last_run:{outcome:'running',session_id:secret}}]})
  await pollOnce(s)
  assert.equal(s.events.at(-1)[1].text,'Running.')
  assert.ok(!JSON.stringify(s.events).includes(secret))
})
