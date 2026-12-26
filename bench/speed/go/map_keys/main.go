package main

import "fmt"

func main() {
	keys := map[string]int{}
	for i := range 1_000_000 {
		keys[fmt.Sprintf("key%d", i)] = i
	}
	total := 0
	for i := range 1_000_000 {
		total += keys[fmt.Sprintf("key%d", i)]
	}
	fmt.Println(len(keys), total)
}
