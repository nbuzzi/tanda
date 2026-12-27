package main

import "fmt"

func main() {
	x := 42
	even := 0
	for range 5_000_000 {
		x = x * 16807 % 2147483647
		if x%2 == 0 {
			even++
		}
	}
	fmt.Println(x, even)
}
