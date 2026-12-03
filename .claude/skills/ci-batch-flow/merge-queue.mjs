#!/usr/bin/env node
// 이 저장소용 얇은 실행 파일: 기본값(중간 브랜치 WooCH16/beta, 병합한 bundle/* 브랜치 지우기)만 주고 코어(harness/operator/merge-queue.mjs)를 부른다.
//   node .claude/skills/ci-batch-flow/merge-queue.mjs [--prs 3,5,8] [--base WooCH16/beta] [--wait-seconds 900] [--max-open 5]
import { cli } from '../../../harness/operator/merge-queue.mjs';

process.exitCode = await cli(process.argv.slice(2), { base: 'WooCH16/beta', deletePrefix: 'bundle/' });
