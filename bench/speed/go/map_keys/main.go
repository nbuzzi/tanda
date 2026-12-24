package main

import (
	"fmt"
	"strconv"
)

func main() {
	keys := map[string]int{}
	for i := 0; i < 1_000_000; i++ {
		keys["key"+strconv.Itoa(i)] = i
	}
	total := 0
	for i := 0; i < 1_000_000; i++ {
		total += keys["key"+strconv.Itoa(i)]
	}
	fmt.Println(len(keys), total)
}
