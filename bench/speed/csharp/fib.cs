Console.WriteLine(Fib(long.Parse(args[0])));

static long Fib(long n) => n < 2 ? n : Fib(n - 1) + Fib(n - 2);
