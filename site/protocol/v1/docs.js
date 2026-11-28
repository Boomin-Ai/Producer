const search = document.querySelector('.search-dialog');
const trigger = document.querySelector('.docs-search');
const input = document.querySelector('#docs-query');
const results = document.querySelector('#search-results');
const status = document.querySelector('#search-status');
let index = [];

async function filterDocs() {
  const terms = input.value.trim().toLowerCase().split(/\s+/).filter(Boolean);
  const matches = index.map(record => {
    const title = record.title.toLowerCase();
    const haystack = title + ' ' + record.text.toLowerCase();
    const score = terms.every(term => haystack.includes(term))
      ? terms.reduce((sum, term) => sum + (title.includes(term) ? 4 : 1), 0) : -1;
    return { record, score };
  }).filter(match => match.score >= 0).sort((a, b) => b.score - a.score).slice(0, 8);
  results.replaceChildren();
  status.textContent = matches.length ? `${matches.length} results` : 'No matching docs';
  for (const {record} of matches) {
    const row = document.createElement('li');
    const link = document.createElement('a');
    link.href = record.url;
    link.textContent = record.title;
    link.addEventListener('click', () => search.close());
    row.append(link);
    results.append(row);
  }
  if (!matches.length) {
    const row = document.createElement('li');
    row.textContent = 'No matching docs.';
    results.append(row);
  }
}

trigger.hidden = false;
async function openSearch() {
  if (search.open) return;
  search.showModal();
  input.focus();
  try {
    if (!index.length) {
      const response = await fetch('search-index.json');
      if (!response.ok) throw Error('Search unavailable');
      index = await response.json();
    }
    filterDocs();
  } catch {
    results.textContent = 'Search is unavailable. Use the documentation sidebar.';
  }
}

trigger.addEventListener('click', openSearch);
search.querySelector('[data-close-search]').addEventListener('click', () => search.close());
input.addEventListener('input', filterDocs);
document.addEventListener('keydown', event => {
  if ((event.metaKey || event.ctrlKey) && event.key.toLowerCase() === 'k') {
    event.preventDefault();
    openSearch();
  }
});

for (const code of document.querySelectorAll('pre > code')) {
  if (!navigator.clipboard) break;
  const frame = document.createElement('div');
  frame.className = 'code-frame';
  const pre = code.parentElement;
  pre.before(frame);
  frame.append(pre);
  const button = document.createElement('button');
  button.type = 'button';
  button.textContent = 'Copy';
  button.addEventListener('click', async () => {
    try {
      await navigator.clipboard.writeText(code.textContent);
      button.textContent = 'Copied';
    } catch {
      button.textContent = 'Copy failed';
    }
    setTimeout(() => { button.textContent = 'Copy'; }, 1600);
  });
  frame.prepend(button);
}
