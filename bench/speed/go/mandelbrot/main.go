package main

import "fmt"

func steps(cr, ci float64) int {
	r, i := 0.0, 0.0
	for n := range 100 {
		rr, ii := r*r, i*i
		if rr+ii > 4.0 {
			return n
		}
		i = 2.0*r*i + ci
		r = rr - ii + cr
	}
	return 100
}

func main() {
	const size = 300
	total := 0
	for y := range size {
		for x := range size {
			total += steps(3.0*float64(x)/size-2.0, 2.0*float64(y)/size-1.0)
		}
	}
	fmt.Println(total)
}
