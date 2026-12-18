import test from 'node:test';
import assert from 'node:assert/strict';
import {materialize} from './elements.mjs';
const source={version:'producer.project/2',edit:{titles:[{id:'a'},{id:'b',start:60,duration:30,style:{motion:{design:'web'}}},{id:'c'}],clips:[],assets:{image:{video:true}}}};
const item={id:'logo',start:3,duration:27};
const clip={...item,id:'card',asset:'image',lane:2};
test('local frames become native elements in paint order',()=>{
 const out=materialize(source,[{plane:'b',titles:[item],clips:[clip]}]);
 assert.deepEqual(out.edit.titles.map(t=>t.id),['a','logo','c']);
 assert.equal(out.edit.titles[1].start,63);
 assert.equal(out.edit.clips[0].start,63);
 assert.equal(source.edit.clips.length,0);
});
test('invalid promotions fail without overwriting existing work',()=>{
 for(const change of [{plane:'no'},{titles:[{...item,duration:28}]},{titles:[{...item,id:'a'}]},{clips:[clip,{...clip,id:'extra'}]},{clips:[{...clip,asset:'missing'}]}])
   assert.throws(()=>materialize(source,[{plane:'b',titles:[item],...change}]));
});
