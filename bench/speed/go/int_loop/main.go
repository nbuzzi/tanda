package main

import (
	"fmt"
	"log"
	"os"
	"strconv"
)

func main() {
	steps, err := strconv.Atoi(os.Args[1])
	if err != nil {
		log.Fatal(err)
	}
	x, even := 42, 0
	for i := 0; i < steps; i++ {
		x = x * 16807 % 2147483647
		if x%2 == 0 {
			even++
		}
	}
	fmt.Println(x, even)
}
