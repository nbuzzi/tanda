const steps = Number(process.argv[2]);
let x = 42;
let even = 0;
for (let i = 0; i < steps; i++) {
  x = (x * 16807) % 2147483647;
  if (x % 2 === 0) even += 1;
}
console.log(`${x} ${even}`);
