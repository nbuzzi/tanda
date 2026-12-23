const map = new Map();
for (let i = 0; i < 1_000_000; i++) map.set(`key${i}`, i);
let total = 0;
for (let i = 0; i < 1_000_000; i++) total += map.get(`key${i}`);
console.log(`${map.size} ${total}`);
