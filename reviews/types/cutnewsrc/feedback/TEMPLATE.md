# One line: what goes wrong

### Kind

wrong result

### Program

```tanda
let sales = read("sales.csv").csv::<{country: Str, amount: Float}>();
sales.map(|s| s.amount).sum()
```

### Input

```csv title="sales.csv"
country,amount
UY,10.5
AR,2
```

### Expected

```text
12.5
```

### Actual

```text
what came out, all of it
```

### Version

the line of `tanda --version`

### System

Linux x64

### Notes

Options such as `--allow-exec=git`, how often it happens, how long it took, what you did instead. Leave it out when there is nothing to say.
