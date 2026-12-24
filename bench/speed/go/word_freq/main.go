package main

import (
	"cmp"
	"fmt"
	"log"
	"os"
	"slices"
	"strings"
)

type entry struct {
	word string
	n    int
}

func main() {
	text, err := os.ReadFile("book.txt")
	if err != nil {
		log.Fatal(err)
	}
	count := map[string]int{}
	for _, word := range strings.Fields(strings.ToLower(string(text))) {
		count[word]++
	}
	words := make([]entry, 0, len(count))
	for word, n := range count {
		words = append(words, entry{word, n})
	}
	slices.SortFunc(words, func(a, b entry) int {
		return cmp.Or(cmp.Compare(b.n, a.n), cmp.Compare(a.word, b.word))
	})
	for _, e := range words[:min(20, len(words))] {
		fmt.Println(e.word, e.n)
	}
}
