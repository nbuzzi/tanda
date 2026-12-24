var size = int.Parse(args[0]);
long total = 0;
for (var y = 0; y < size; y++)
{
    for (var x = 0; x < size; x++) total += Steps(3.0 * x / size - 2, 2.0 * y / size - 1);
}
Console.WriteLine(total);

static int Steps(double cr, double ci)
{
    double r = 0, i = 0;
    for (var n = 0; n < 100; n++)
    {
        double rr = r * r, ii = i * i;
        if (rr + ii > 4) return n;
        i = 2 * r * i + ci;
        r = rr - ii + cr;
    }
    return 100;
}
