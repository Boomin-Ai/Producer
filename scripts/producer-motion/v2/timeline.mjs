// Compile editable native cues against a private project/2 snapshot.
// Never write to the source project or embed executable code in an edit.
import {readFile,writeFile} from "node:fs/promises";
import {resolve} from "node:path";
import {pathToFileURL} from "node:url";
import {loadPackage} from "./pack.mjs";

export function compile(project,manifest,cues) {
  const clone=structuredClone(project);
  const edit=clone.edit;
  if (clone.version!=="producer.project/2" || edit.fps!==manifest.fps)
    throw Error("Expected producer.project/2 with matching frame rate");
  const markers=[...(manifest.markers??[])];
  for (const c of edit.clips) {
    if (c.muted || c.lane>=0) continue;
    for (const word of edit.assets[c.asset].words??[]) {
      const local=word.start-c.sourceIn;
      if (local>=0 && local<c.duration)
        markers.push({frame:c.start+local,name:"word/"+word.text.toLowerCase()});
    }
  }
  markers.sort((a,b)=>a.frame-b.frame);
  function frame(at) {
    if(Number.isSafeInteger(at)) return at;
    const match=markers.filter(m=>m.name===at.marker)[at.index??0];
    const value=match?.frame+(at.offset??0);
    if (!Number.isSafeInteger(value)) throw Error("Invalid cue point "+JSON.stringify(at));
    return value;
  }
  const ids=new Set(edit.titles.map(t=>t.id));
  // Flatten reusable groups into individual editable titles, never a movie.
  function* expand(items,origin=0,limit=manifest.frames,prefix="",depth=0) {
    if (depth>8 || !Array.isArray(items)) throw Error("Invalid group nesting");
    for(const item of items) {
      const at=origin+frame(item.at), until=origin+frame(item.until);
      if(at<origin || until>limit || until<=at) throw Error("Cue outside group");
      if(item.group) {
        if(!/^[a-zA-Z0-9_-]{1,24}$/.test(item.id??"")) throw Error("Invalid group id");
        yield* expand(item.group,at,until,prefix+item.id+"-",depth+1);
      } else {
        if(!item.title?.id) throw Error("Missing title id");
        yield {at,until,title:{...structuredClone(item.title),id:prefix+item.title.id}};
      }
    }
  }
  for (const {at,until,title} of expand(cues)) {
    const start=frame(at), end=frame(until);
    if(start<0 || end<=start || end>manifest.frames || !title.id || ids.has(title.id))
      throw Error("Invalid range or duplicate title "+title.id);
    ids.add(title.id);
    edit.titles.push({...title,start,duration:end-start});
  }
  edit.titles.sort((a,b)=>a.start-b.start);
  return clone;
}
if(process.argv[1] && pathToFileURL(resolve(process.argv[1])).href===import.meta.url){
  const [dir,input,output]=process.argv.slice(2);
  if(!output) throw Error("Usage: node timeline.mjs package.motion source.json new.json");
  const {manifest}=await loadPackage(dir);
  const read=async file=>JSON.parse(await readFile(file,"utf8"));
  const result=compile(await read(input),manifest,await read(resolve(dir,"cues.json")));
  await writeFile(output,JSON.stringify(result),{flag:"wx"});
}
