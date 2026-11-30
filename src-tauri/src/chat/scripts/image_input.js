(() => {
  const inputs = [...document.querySelectorAll('input[type="file"]')].filter((i) => !i.disabled);
  const takes = (i) => !i.accept || /image|png|\*/i.test(i.accept);
  return inputs.find((i) => i.accept && /image|png/i.test(i.accept) && i.multiple)
    || inputs.find((i) => i.accept && /image|png/i.test(i.accept))
    || inputs.find((i) => takes(i) && i.multiple)
    || inputs.find(takes)
    || null;
})()