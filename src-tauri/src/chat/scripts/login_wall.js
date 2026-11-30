
const owLoginWall = () => {
  const url = location.href;
  if (/\/(login|signin|sign-in|auth)(\/|$|\?)|accounts\.google\.|ServiceLogin/i.test(url)) return true;
  const shown = (el) => {
    const r = el.getBoundingClientRect();
    return r.width > 8 && r.height > 8;
  };
  const label = (el) => ((el.innerText || el.getAttribute('aria-label') || '')).replace(/\s+/g, ' ').trim();
  const nodes = [...document.querySelectorAll('button, a, [role="button"], h1, h2')].filter(shown);
  return nodes.some((el) => /^(log in|sign in|sign up|continue with google|continue with email|continue with apple)$/i.test(label(el)))
    || nodes.some((el) => (el.tagName === 'H1' || el.tagName === 'H2') && /sign in|log in/i.test(label(el)));
};
