var numbers = new long[1_000_000];
for (long i = 0; i < numbers.Length; i++) numbers[i] = i * i % 1_000_003 * 617 % 999_983;
Array.Sort(numbers);
Console.WriteLine($"{numbers[0]} {numbers[500_000]} {numbers[^1]}");
