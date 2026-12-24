```tanda
fn double(n: Int) -> Int { n * 2 }

test "doubles" {
  assert double(4) == 8;
}
```

Lo que un test cambia en los archivos se deshace cuando termina. Un test que falla muestra los dos lados de la comparación.
