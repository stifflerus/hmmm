fn main() {
    let mut failed = false;
    for report in (0..).map_while(hmmm_android_test::run_step) {
        failed |= report.contains("FAILED");
        print!("{report}");
    }
    std::process::exit(failed as i32);
}
