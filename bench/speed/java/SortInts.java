import java.util.Arrays;

class SortInts {
    public static void main(String[] args) {
        long[] numbers = new long[1_000_000];
        for (int i = 0; i < numbers.length; i++) numbers[i] = (long) i * i % 1_000_003 * 617 % 999_983;
        Arrays.sort(numbers);
        System.out.println(numbers[0] + " " + numbers[500_000] + " " + numbers[numbers.length - 1]);
    }
}
