// Local stdio only. The operator selects input packages and output directory
// at launch. Model arguments cannot supply paths or execute programs.
import {createInterface} from 'node:readline'
import {join} from 'node:path'
import {realpathSync} from 'node:fs'
import {session} from './session.mjs'
const object=(properties={},required=[])=>({type:'object',properties,required,additionalProperties:false})
const plan={type:'object',description:'producer.author/1 plan. Call producer_contract for examples.'}
const slug={type:'string',pattern:'^[a-zA-Z0-9][a-zA-Z0-9_-]{0,63}$'}
const tools=[
  ['contract','Get the authoring contract and operation examples',object()],
  ['inspect','Read timeline, tabs, media, IDs and digest. Library 0 is the active source.',object({library:{type:'integer',minimum:0}})],
  ['words','Read source transcript projected onto a lane',object({lane:{type:'integer'}},['lane'])],
  ['review','Check both orientations for pacing, legibility and timing',object()],
  ['preview','Validate a proposed variant without writing',object({plan},['plan'])],
  ['apply','Save a new editable variant in the selected draft folder',object({plan,slug},['plan','slug'])]
].map(([action,description,inputSchema])=>({name:'producer_'+action,description,inputSchema,
  annotations:{readOnlyHint:action!=='apply',destructiveHint:false,openWorldHint:false}}))
export async function serve(input,output,libraries){
  const folder=realpathSync(output)
  const paths=[input,...libraries]
  const lines=createInterface({input:process.stdin,crlfDelay:Infinity})
  for await(const line of lines){
    let msg
    const send=result=>console.log(JSON.stringify({jsonrpc:'2.0',id:msg?.id??null,...result}))
    try {
      if(Buffer.byteLength(line)>8388608) throw Error('Request too large')
      msg=JSON.parse(line)
      if(msg.id===undefined) continue
      if(msg.method==='initialize'){
        const v=msg.params?.protocolVersion
        send({result:{protocolVersion:['2024-11-05','2025-03-26','2025-06-18','2025-11-25'].includes(v)?v:'2025-06-18',
          capabilities:{tools:{}},serverInfo:{name:'producer-editorial',version:'1.0.0'}}})
      } else if(msg.method==='ping') send({result:{}})
      else if(msg.method==='tools/list') send({result:{tools}})
      else if(msg.method==='tools/call'){
        const tool=tools.find(t=>t.name===msg.params?.name)
        if(!tool) throw Error('Unknown tool')
        const action=tool.name.slice(9),a=msg.params.arguments??{}
        if(Object.keys(a).some(k=>!Object.hasOwn(tool.inputSchema.properties,k))) throw Error('Unknown argument')
        const index=a.library??0
        if(!Number.isInteger(index)||!paths[index]) throw Error('Unknown library')
        if(action==='apply' && (typeof a.slug!=='string'||!new RegExp(slug.pattern).test(a.slug))) throw Error('Invalid draft name')
        const run=session(paths[index],index?[]:libraries)
        const result=run(action,{...a,out:action==='apply'?join(folder,a.slug+'.produceredit'):undefined})
        send({result:{content:[{type:'text',text:JSON.stringify(result)}]}})
      } else send({error:{code:-32601,message:'Unknown method'}})
    }catch(e){
      if(msg?.method==='tools/call') send({result:{isError:true,content:[{type:'text',text:e.message}]}})
      else send({error:{code:msg?-32602:-32700,message:e.message}})
    }
  }
}
