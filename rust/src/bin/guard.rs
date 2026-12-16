fn main() {
    // 부르는 쪽의 출력 핸들이 자식을 거쳐 분리 실행에 넘어가지 않게 한다
    terrarium_harness::port::exec::block_handle_inheritance();
    terrarium_harness::guard::main_entry()
}

