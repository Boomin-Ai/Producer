// Match production-contract validate::valid_id. Composition layer IDs
// have a separate schema and never go through this validator.
export function validItemId(id){
  return typeof id==='string' && /^[a-z][a-z0-9-]{0,63}$/.test(id)
    && id!=='constructor' && id!=='prototype'
}
