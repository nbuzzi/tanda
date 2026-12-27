package main

import (
	"fmt"
	"slices"
)

func main() {
	numbers := make([]int, 1_000_000)
	for i := range numbers {
		numbers[i] = i * i % 1_000_003 * 617 % 999_983
	}
	slices.Sort(numbers)
	fmt.Println(numbers[0], numbers[500_000], numbers[len(numbers)-1])
}
