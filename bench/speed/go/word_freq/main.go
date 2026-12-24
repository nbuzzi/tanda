package main

import (
	"cmp"
	"fmt"
	"log"
	"os"
	"slices"
	"strings"
)

func main() {
	text, err := os.ReadFile("book.txt")
	if err != nil {
		log.Fatal(err)
	}
	count := map[string]int{}
	for _, word := range strings.Fields(strings.ToLower(string(text))) {
		count[word]++
	}
	words := make([]string, 0, len(count))
	for word := range count {
		words = append(words, word)
	}
	slices.SortFunc(words, func(a, b string) int {
		return cmp.Or(cmp.Compare(count[b], count[a]), cmp.Compare(a, b))
	})
	for _, word := range words[:min(20, len(words))] {
		fmt.Println(word, count[word])
	}
}
