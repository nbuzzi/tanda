const numbers = Array.from({ length: 1_000_000 }, (_, i) => (((i * i) % 1_000_003) * 617) % 999_983);
numbers.sort((a, b) => a - b);
console.log(`${numbers[0]} ${numbers[500_000]} ${numbers.at(-1)}`);
