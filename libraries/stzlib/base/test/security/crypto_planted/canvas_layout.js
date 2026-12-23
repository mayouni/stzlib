// Layout only. An RSA or TLS mention here is a comment.
const palette = ['#ae5256', '#de5000', '#dada55', '#c4c4c4'];

/*
 * sha256(frame) was used as a cache key,
 * with AES for the saved copy.
 */
function place(boxes, width) {
  let dh = 0;
  for (const box of boxes) {
    dh = Math.max(dh, box.bottom - box.top);
    box.shape = box.universal ? 'round' : 'square';
  }
  return { dh, width, link: 'https://example.com/help' };
}

const settled = boxes => boxes.every(b => b.saes256 === undefined);
module.exports = { place, settled, palette };
