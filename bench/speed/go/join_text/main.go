package main

import (
	"fmt"
	"strings"
)

func main() {
	var b strings.Builder
	for i := 0; i < 1_000_000; i++ {
		if i > 0 {
			b.WriteByte('\n')
		}
		fmt.Fprintf(&b, "item %d: %d", i, i*3)
	}
	text := b.String()
	fmt.Println(len(text), text[len(text)-12:])
}
