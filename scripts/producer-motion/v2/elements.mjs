// Substitute explicitly authored native elements for sampled web planes.
// Never infer editable semantics from pixels. All times are local frames.
import {readFile, writeFile} from 'node:fs/promises';
import {pathToFileURL} from 'node:url';

export function materialize(source, recipes) {
  const result=structuredClone(source);
  const {edit}=result;
  if(result.version!=='producer.project/2'||!Array.isArray(recipes)||!recipes.length)
    throw Error('Expected a project and element recipes');
  const used=new Set([...edit.titles,...edit.clips].map(x=>x.id));
  const pending=new Map(recipes.map(r=>[r.plane,r]));
  if(pending.size!==recipes.length) throw Error('Duplicate plane');
  edit.titles=edit.titles.flatMap(plane=>{
    const r=pending.get(plane.id);
    if(!r) return [plane];
    if(plane.style?.motion?.design!=='web') throw Error('Expected a web plane');
    pending.delete(plane.id);
    function place(element) {
      const {id,start,duration}=element;
      if(!id||used.has(id)) throw Error('Duplicate or missing element ID');
      if(!Number.isSafeInteger(start)||!Number.isSafeInteger(duration)||start<0||duration<1||start+duration>plane.duration)
        throw Error('Element outside plane');
      used.add(id);
      return {...structuredClone(element),start:start+plane.start};
    }
    const {titles=[],clips=[]}=r;
    if(!titles.length&&!clips.length) throw Error('Empty replacement');
    for(const item of clips){
      if(!Object.hasOwn(edit.assets,item.asset)||!Number.isSafeInteger(item.lane)||item.lane<1)
        throw Error('Missing visual asset or lane');
      const clip=place(item);
      if(edit.clips.some(c=>c.lane===clip.lane&&clip.start<c.start+c.duration&&c.start<clip.start+clip.duration))
        throw Error('Occupied lane');
      edit.clips.push(clip);
    }
    return titles.map(place);
  });
  if(pending.size) throw Error('Unknown plane');
  return result;
}
if(process.argv[1]&&import.meta.url===pathToFileURL(process.argv[1]).href){
  const [src,map,out]=process.argv.slice(2);
  const load=async p=>JSON.parse(await readFile(p,'utf8'));
  const result=materialize(await load(src),await load(map));
  await writeFile(out,JSON.stringify(result),{flag:'wx'});
}
