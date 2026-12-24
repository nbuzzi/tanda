function steps(cr, ci) {
  let r = 0;
  let i = 0;
  for (let n = 0; n < 100; n++) {
    const rr = r * r;
    const ii = i * i;
    if (rr + ii > 4) return n;
    i = 2 * r * i + ci;
    r = rr - ii + cr;
  }
  return 100;
}

const size = Number(process.argv[2]);
let total = 0;
for (let y = 0; y < size; y++) {
  for (let x = 0; x < size; x++) {
    total += steps((3 * x) / size - 2, (2 * y) / size - 1);
  }
}
console.log(String(total));
