const text = Array.from({ length: 1_000_000 }, (_, i) => `item ${i}: ${i * 3}`).join("\n");
console.log(`${text.length} ${text.slice(-12)}`);
