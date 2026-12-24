```tanda
fn double(n: Int) -> Int { n * 2 }

test "doubles" {
  assert double(4) == 8;
}
```

What a test changes in files is taken back when it ends. A test that fails shows both sides of the comparison.
