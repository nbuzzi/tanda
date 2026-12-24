#!/usr/bin/env python3
"""Large functions: big.py KIND N prints a program."""
import sys
kind, n = sys.argv[1], int(sys.argv[2])
if kind == "lines": # n statements one after another, each may fail
    print("let mut x = 1;\n" + "\n".join(f"x = x * 3 % {1000 + i} + {i};" for i in range(n)) + "\nx")
elif kind == "live": # n variables that all live until the end
    print("fn f(x: Int) -> Int {\n" + "\n".join(f"let a{i} = x * {i + 3};" for i in range(n)) + "\n" + "let mut s = 0;\n" + "\n".join(f"s += a{i};" for i in range(n)) + "\ns }\nf(3)")
elif kind == "prints":
    print("\n".join(f'print(f"line {i} {{{i} + 1}}");' for i in range(n)))
elif kind == "texts": # variables of text, which every error has to give back
    print("\n".join(f'let t{i} = str({i}) + "x";' for i in range(n)) + "\n" + "+".join(f"t{i}.len()" for i in range(min(n, 100))))
elif kind == "ifs":
    print("fn f(x: Int) -> Int { let mut s = 0;\n" + "\n".join(f"if x % {i + 2} == 0 {{ s += {i}; }} else {{ s -= 1; }}" for i in range(n)) + "\ns }\nf(5040)")
elif kind == "list":
    print("let a = [" + ", ".join(str(i * 7) for i in range(n)) + "]; a.sum()")
elif kind == "records":
    print("struct R { a: Int, b: Str, c: Float }\nlet a = [" + ",\n".join(f'R {{ a: {i}, b: "n{i}", c: {i}.5 }}' for i in range(n)) + "];\na.len()")
elif kind == "funcs":
    print("\n".join(f"fn f{i}(x: Int) -> Int {{ if x > {i} {{ x * {i} }} else {{ x + 1 }} }}" for i in range(n)) + "\nlet mut s = 0;\n" + "\n".join(f"s += f{i}(s % 100);" for i in range(n)) + "\ns")
elif kind == "deep": # calls inside of each other with n variables that live over the call
    print("fn f(x: Int, d: Int) -> Int {\n" + "\n".join(f"let a{i} = x + {i};" for i in range(n)) + "\nlet mut s = if d == 0 { 0 } else { f(x, d - 1) };\n" + "\n".join(f"s = (s + a{i}) % 1000003;" for i in range(n)) + "\ns }\nprint(f(3, 10));\nprint(f(3, 500));\nf(3, 990)")
