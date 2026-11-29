import assert from 'node:assert/strict';
import {test} from 'node:test';
import {showLanding} from '../site/appearances.js';
test('anonymous guests submit to Boomin and see a private receipt', async()=>{
  const request=new Request('https://producer.dev/attniscurrency');
  const page=showLanding(request);
  assert.match(page.headers.get('Content-Security-Policy'),/form-action https:\/\/api.boomin.ai/);
  assert.equal(page.headers.get('Referrer-Policy'),'strict-origin');
  const html=await page.text();
  assert.match(html,/method="post" action="https:\/\/api\.boomin\.ai\/v1\/connect\/show-appearances\/attniscurrency"/);
  assert.match(html,/name="id" value="[a-f0-9-]{36}"/);
  assert.match(html,/og:title/);assert.match(html,/<audio controls/);
  const receipt=showLanding(new Request(request.url+'?request=received'));
  assert.equal(receipt.headers.get('X-Robots-Tag'),'noindex, noarchive');
  assert.match(await receipt.text(),/<h1>Request sent/);
});
