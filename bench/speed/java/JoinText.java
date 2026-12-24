class JoinText {
    public static void main(String[] args) {
        var text = new StringBuilder();
        for (int i = 0; i < 1_000_000; i++) {
            if (i > 0) text.append('\n');
            text.append("item ").append(i).append(": ").append(i * 3);
        }
        System.out.println(text.length() + " " + text.substring(text.length() - 12));
    }
}
