package main

import (
	"fmt"
	"strings"
	"unicode/utf8"
)

func main() {
	items := make([]string, 1_000_000)
	for i := range items {
		items[i] = fmt.Sprintf("item %d: %d", i, i*3)
	}
	text := strings.Join(items, "\n")
	fmt.Println(utf8.RuneCountInString(text), text[len(text)-12:])
}
