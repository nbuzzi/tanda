class IntLoop {
    public static void main(String[] args) {
        long steps = Long.parseLong(args[0]);
        long x = 42, even = 0;
        for (long i = 0; i < steps; i++) {
            x = x * 16807 % 2147483647;
            if (x % 2 == 0) even++;
        }
        System.out.println(x + " " + even);
    }
}
