(() => {
  const re = /[A-Za-z0-9._%+\-]+@[A-Za-z0-9.\-]+\.[A-Za-z]{2,}/;
  for (const el of document.querySelectorAll('[data-email], [data-identifier]')) {
    const v = el.getAttribute('data-email') || el.getAttribute('data-identifier') || '';
    const m = v.match(re);
    if (m) return m[0];
  }
  for (const el of document.querySelectorAll('[aria-label]')) {
    const m = (el.getAttribute('aria-label') || '').match(re);
    if (m) return m[0];
  }
  const text = document.body ? document.body.innerText.slice(0, 8000) : '';
  const m = text.match(re);
  return m ? m[0] : '';
})()