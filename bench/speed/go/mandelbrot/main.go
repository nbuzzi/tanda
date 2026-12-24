package main

import (
	"fmt"
	"log"
	"os"
	"strconv"
)

func steps(cr, ci float64) int {
	r, i := 0.0, 0.0
	for n := 0; n < 100; n++ {
		rr, ii := r*r, i*i
		if rr+ii > 4 {
			return n
		}
		i = 2*r*i + ci
		r = rr - ii + cr
	}
	return 100
}

func main() {
	size, err := strconv.Atoi(os.Args[1])
	if err != nil {
		log.Fatal(err)
	}
	total := 0
	for y := 0; y < size; y++ {
		for x := 0; x < size; x++ {
			total += steps(3*float64(x)/float64(size)-2, 2*float64(y)/float64(size)-1)
		}
	}
	fmt.Println(total)
}
