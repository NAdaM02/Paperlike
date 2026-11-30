(() => {
  const ok = (i) => !i.disabled && (!i.accept || /pdf|application|\*|\.md|text/i.test(i.accept));
  const inputs = [...document.querySelectorAll('input[type="file"]')].filter(ok);
  return inputs.find((i) => i.multiple) || inputs[0] || null;
})()