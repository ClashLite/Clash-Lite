// Keep the CLI in a separate process while sharing its code with the JNI library.
extern int clashlite_concord_cli(int count, char **arguments);

int main(int argc, char **argv) {
    return clashlite_concord_cli(argc - 1, argv + 1);
}
